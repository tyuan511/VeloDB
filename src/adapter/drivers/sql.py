class SqlDatabase:
    DIALECTS = {
        "duckdb": ("duckdb", "duckdb"),
        "sqlserver": ("mssql+pymssql", "tsql"),
        "oracle": ("oracle+oracledb", "oracle"),
        "bigquery": ("bigquery", "bigquery"),
        "snowflake": ("snowflake", "snowflake"),
        "clickhouse": ("clickhousedb", "clickhouse"),
        "databricks": ("databricks", "databricks"),
        "redshift": ("redshift+psycopg2", "redshift"),
        "cockroachdb": ("cockroachdb+psycopg2", "postgres"),
    }

    def __init__(self, cfg):
        import sqlalchemy as sa

        self.sa, self.cfg = sa, cfg
        self.driver = cfg["driver"]
        dialect, self.grammar = self.DIALECTS[self.driver]
        options = {}
        if self.driver == "duckdb":
            if not os.path.isfile(cfg["file"]):
                raise ValueError("DuckDB 文件不存在")
            uri = sa.URL.create("duckdb", database=cfg["file"])
            options["connect_args"] = {"read_only": cfg["read_only"]}
            if cfg["read_only"]:
                options["connect_args"]["config"] = {
                    "enable_external_access": "false",
                    "lock_configuration": "true",
                }
        else:
            uri = sa.engine.make_url(cfg["uri"]).set(drivername=dialect)
            if self.driver == "clickhouse" and cfg["uri"].startswith(
                "clickhouse+https:"
            ):
                uri = uri.update_query_dict({"secure": "true"})
        self.engine = sa.create_engine(uri, hide_parameters=True, **options)

    def schemas(self):
        if self.driver == "duckdb":
            with self.engine.connect() as conn:
                return list(
                    conn.exec_driver_sql(
                        "SELECT schema_name FROM duckdb_schemas() WHERE database_name=current_database() ORDER BY (schema_name='main') DESC, schema_name"
                    ).scalars()
                )
        inspector = self.sa.inspect(self.engine)
        default = inspector.default_schema_name
        if self.driver == "bigquery":
            default = self.engine.url.database or default
        elif self.driver == "databricks":
            default = self.engine.url.query.get("schema") or default
        elif self.driver == "clickhouse":
            default = self.engine.url.database or default
        names = inspector.get_schema_names()
        internal = {"information_schema", "pg_catalog", "sys", "INFORMATION_SCHEMA"}
        return list(
            dict.fromkeys(
                ([default] if default else []) + [n for n in names if n not in internal]
            )
        ) or ["main"]

    def schema(self, name):
        return name or self.schemas()[0]

    def catalog(self, name):
        schema = self.schema(name)
        inspector = self.sa.inspect(self.engine)
        try:
            views = inspector.get_view_names(schema=schema)
        except NotImplementedError:
            views = []
        tables = inspector.get_table_names(schema=schema)
        if self.driver == "bigquery" and not self.engine.url.database:
            # The BigQuery dialect returns dataset.table from project-wide URLs.
            tables = [name.rsplit(".", 1)[-1] for name in tables]
            views = [name.rsplit(".", 1)[-1] for name in views]
        return objects(
            [schema] + [s for s in self.schemas() if s != schema], schema, tables, views
        )

    def structure(self, schema, table):
        schema = self.schema(schema)
        if self.driver == "duckdb":
            return self.duckdb_structure(schema, table)
        inspector = self.sa.inspect(self.engine)
        try:
            primary = inspector.get_pk_constraint(table, schema=schema) or {}
        except NotImplementedError:
            primary = {}
        keys = primary.get("constrained_columns") or []
        cols = [
            column(
                c["name"],
                str(c["type"]),
                c["name"] in keys,
                c.get("nullable", True),
                str(c["default"]) if c.get("default") is not None else None,
            )
            for c in inspector.get_columns(table, schema=schema)
        ]
        try:
            indexes = inspector.get_indexes(table, schema=schema)
        except NotImplementedError:
            indexes = []
        ddl = ""
        if self.driver == "clickhouse":
            with self.engine.connect() as conn:
                ddl = (
                    conn.exec_driver_sql(
                        "SHOW CREATE TABLE "
                        + self.quote(schema)
                        + "."
                        + self.quote(table)
                    ).scalar()
                    or ""
                )
        return table_structure(
            schema,
            table,
            cols,
            ddl=ddl,
            indexes=[
                dict(
                    name=i["name"],
                    columns=", ".join(c or "(expression)" for c in i["column_names"]),
                    method="",
                    is_unique=bool(i["unique"]),
                    size="-",
                    scans="-",
                )
                for i in indexes
            ],
            constraints=[
                dict(
                    name=primary.get("name") or "PRIMARY KEY",
                    constraint_type="PRIMARY KEY",
                    definition=", ".join(keys),
                )
            ]
            if keys
            else [],
        )

    def duckdb_structure(self, schema, table):
        # DuckDB's native catalog includes views and constraints that its
        # PostgreSQL compatibility catalog cannot represent.
        predicate = (
            " WHERE database_name=current_database() AND schema_name=? AND table_name=?"
        )
        with self.engine.connect() as conn:

            def rows(sql):
                return conn.exec_driver_sql(sql + predicate, (schema, table)).all()

            constraints = rows(
                "SELECT constraint_name, constraint_type, constraint_text, constraint_column_names FROM duckdb_constraints()"
            )
            pks = {
                k
                for _, kind, _, names in constraints
                if kind == "PRIMARY KEY"
                for k in names
            }
            fields = rows(
                "SELECT column_name, data_type, is_nullable, column_default, column_index FROM duckdb_columns()"
            )
            columns = [
                column(n, t, n in pks, nullable, default)
                for n, t, nullable, default, _ in sorted(fields, key=lambda r: r[4])
            ]
            if not columns:
                raise ValueError("找不到表或视图")
            indexes = [
                dict(
                    name=name,
                    columns=expr,
                    method="ART",
                    is_unique=unique,
                    size="-",
                    scans="-",
                )
                for name, expr, unique in rows(
                    "SELECT index_name, expressions, is_unique FROM duckdb_indexes()"
                )
            ]
            ddl = rows("SELECT sql FROM duckdb_tables()")
            if not ddl:
                ddl = conn.exec_driver_sql(
                    "SELECT sql FROM duckdb_views() WHERE database_name=current_database() AND schema_name=? AND view_name=?",
                    (schema, table),
                ).all()
        return table_structure(
            schema,
            table,
            columns,
            ddl=ddl[0][0] if ddl else "",
            indexes=indexes,
            constraints=[
                dict(name=name, constraint_type=kind, definition=expr)
                for name, kind, expr, _ in constraints
            ],
        )

    def quote(self, name):
        return self.engine.dialect.identifier_preparer.quote_identifier(name)

    def relation(self, schema, table):
        return self.sa.table(table, schema=self.schema(schema))

    def read_sql(self, text, predicate=False):
        # Locked connections only compile a small, side-effect-free SELECT grammar.
        # Render the checked tree. Comments and the user's raw SQL never reach the driver.
        import sqlglot
        from sqlglot import exp

        trees = sqlglot.parse(
            ("SELECT 1 WHERE " if predicate else "") + text, read=self.grammar
        )
        if len(trees) != 1 or not isinstance(trees[0], exp.Select):
            raise ValueError("只读模式需要单条 SELECT 查询")
        tree = trees[0]
        allowed = {
            "select",
            "from",
            "table",
            "column",
            "identifier",
            "literal",
            "star",
            "where",
            "and",
            "or",
            "not",
            "eq",
            "neq",
            "gt",
            "gte",
            "lt",
            "lte",
            "is",
            "null",
            "boolean",
            "like",
            "between",
            "in",
            "paren",
            "order",
            "ordered",
            "limit",
            "offset",
            "alias",
            "count",
            "sum",
            "avg",
            "min",
            "max",
            "group",
            "having",
            "distinct",
            "add",
            "sub",
            "mul",
            "div",
            "neg",
            "join",
            "tablealias",
        }
        if any(node.key not in allowed for node in tree.walk()):
            raise ValueError("只读查询支持字段、筛选、排序、连接和常用聚合")
        if self.driver == "duckdb" and any(
            not isinstance(table.this, exp.Identifier)
            or any(c in table.name for c in ("/", "\\", ".", ":"))
            for table in tree.find_all(exp.Table)
        ):
            raise ValueError("只读查询需要当前数据库中的表名")
        if predicate:
            if set(k for k, v in tree.args.items() if v) != {"expressions", "where"}:
                raise ValueError("请输入单个筛选条件")
            tree = tree.args["where"].this
        return tree.sql(dialect=self.grammar, comments=False)

    def query(self, args):
        text = self.read_sql(args["text"]) if args["locked"] else args["text"]
        with self.engine.begin() as conn:
            rs = conn.exec_driver_sql(text)
            if not rs.returns_rows:
                n = max(0, rs.rowcount)
                return result([], [], n, f"影响 {n} 行")
            rows = rs.fetchmany(MAX_ROWS + 1)
            return result(
                list(rs.keys()),
                rows[:MAX_ROWS],
                message=f"显示前 {MAX_ROWS} 行" if len(rows) > MAX_ROWS else None,
            )

    def browse(self, args):
        sa = self.sa
        limit, offset = window(args)
        relation = self.relation(args["schema"], args["table"])
        stmt = sa.select(sa.literal_column("*")).select_from(relation)
        if args.get("where_clause"):
            stmt = stmt.where(
                sa.literal_column(self.read_sql(args["where_clause"], predicate=True))
            )
        sort = args.get("sort_col")
        if sort:
            field = sa.column(sort)
            stmt = stmt.order_by(field.asc() if args["sort_asc"] else field.desc())
        elif self.driver == "sqlserver":
            stmt = stmt.order_by(sa.literal_column("(SELECT NULL)"))
        stmt = stmt.limit(limit + 1)
        if offset:
            stmt = stmt.offset(offset)
        with self.engine.connect() as conn:
            rows = [[cell(v) for v in row] for row in conn.execute(stmt)]
        return page(rows, limit, offset)

    def dispatch(self, op, args):
        if op == "test":
            with self.engine.connect() as conn:
                conn.exec_driver_sql(
                    "SELECT 1 FROM DUAL" if self.driver == "oracle" else "SELECT 1"
                ).first()
            return self.engine.dialect.name
        if op == "databases":
            return [self.cfg["database"]]
        if op == "schemas":
            return self.schemas()
        if op == "objects":
            return self.catalog(args["schema"])
        if op == "structure":
            return self.structure(args["schema"], args["table"])
        if op == "page":
            return self.browse(args)
        if op == "query":
            return self.query(args)
        if op == "explain" and self.driver in {
            "duckdb",
            "clickhouse",
            "redshift",
            "cockroachdb",
            "snowflake",
            "databricks",
        }:
            sql = self.read_sql(args["text"])
            with self.engine.connect() as conn:
                rows = [
                    list(map(str, r)) for r in conn.exec_driver_sql("EXPLAIN " + sql)
                ]
            return dict(
                nodes=[
                    dict(
                        depth=0,
                        operation=r[0],
                        detail=r[-1],
                        actual_rows="-",
                        time_ms="-",
                        time_pct=0,
                        is_warn=False,
                    )
                    for r in rows
                ],
                raw_json=json.dumps(rows),
                total_time_ms=0,
                planning_time_ms=0,
                shared_hit_blocks=0,
                warnings=0,
            )
        raise ValueError("该驱动未提供此操作")
