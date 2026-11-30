class DocumentDatabase:
    group = "集合"

    def __init__(self, cfg):
        self.cfg = cfg
        self.db = cfg["database"]
        self.uri = urlsplit(cfg["uri"])

    def databases(self):
        return [self.db]

    def dispatch(self, op, args):
        if op == "test":
            self.ping()
            return self.cfg["driver"]
        if op == "databases":
            return self.databases()
        if op == "schemas":
            return [self.db]
        if op == "objects":
            return objects([self.db], self.db, self.names(), group=self.group)
        if op == "structure":
            return table_structure(
                self.db,
                args["table"],
                [column("document", "JSON")],
            )
        if op == "query":
            spec = json.loads(args["text"])
            if not isinstance(spec, dict):
                raise ValueError(
                    '需要 JSON 对象，例如 {"collection":"items","limit":100}'
                )
            if "command" in spec and isinstance(self, RedisDatabase):
                return self.command(spec["command"])
            if set(spec) - {
                "collection",
                "filter",
                "limit",
                "offset",
                "sort",
                "descending",
            }:
                raise ValueError(
                    "查询可用字段为 collection、filter、limit、offset、sort、descending"
                )
            args = dict(
                table=spec["collection"],
                limit=spec.get("limit", 100),
                offset=spec.get("offset", 0),
                filter=spec.get("filter", {}),
                sort_col=spec.get("sort"),
                sort_asc=not spec.get("descending", False),
            )
        if op not in ("page", "query"):
            raise ValueError("此驱动支持集合浏览和 JSON 查询")
        limit, offset = window(args)
        where = (
            json.loads(args["where_clause"])
            if args.get("where_clause")
            else args.get("filter", {})
        )
        if not isinstance(where, dict):
            raise ValueError("筛选条件需要 JSON 对象")
        key = args.get("sort_col")
        if key == "document":
            raise ValueError("请在 JSON 查询中指定具体排序字段")
        docs = self.fetch(
            args["table"], where, key, args.get("sort_asc", True), offset, limit + 1
        )
        rows = [[cell(d)] for d in docs]
        return (
            result(["document"], rows[:limit])
            if op == "query"
            else page(rows, limit, offset)
        )

    def ping(self):
        self.names()


class MongoDatabase(DocumentDatabase):
    def __init__(self, cfg):
        super().__init__(cfg)
        import pymongo

        self.client = pymongo.MongoClient(cfg["uri"], serverSelectionTimeoutMS=15000)
        self.database = self.client[self.db]

    def ping(self):
        self.database.command("ping")

    def databases(self):
        return list(dict.fromkeys([self.db, *self.client.list_database_names()]))

    def names(self):
        return self.database.list_collection_names()

    def fetch(self, table, where, sort, asc, offset, limit):
        from bson import json_util

        cursor = (
            self.database[table]
            .find(json_util.loads(json.dumps(where)))
            .skip(offset)
            .limit(limit)
        )
        if sort:
            cursor = cursor.sort(sort, 1 if asc else -1)
        with cursor:
            return [json_util.dumps(doc, ensure_ascii=False) for doc in cursor]


class RedisDatabase(DocumentDatabase):
    group = "键空间"

    def __init__(self, cfg):
        super().__init__(cfg)
        import redis

        scheme = "rediss" if self.uri.scheme in ("rediss", "valkeys") else "redis"
        uri = urlunsplit((scheme, self.uri.netloc, "/" + self.db, self.uri.query, ""))
        self.client = redis.Redis.from_url(
            uri, socket_timeout=15, socket_connect_timeout=10
        )

    def ping(self):
        self.client.ping()

    def names(self):
        return ["keys"]

    def fetch(self, table, where, sort, asc, offset, limit):
        if table != "keys" or sort or set(where) - {"match", "type"}:
            raise ValueError('键浏览支持 {"match":"prefix:*","type":"string"}')
        keys = list(
            itertools.islice(
                self.client.scan_iter(
                    match=where.get("match"), _type=where.get("type"), count=200
                ),
                offset,
                offset + limit,
            )
        )
        with self.client.pipeline(transaction=False) as pipe:
            for key in keys:
                pipe.type(key).ttl(key)
            attrs = pipe.execute()
        return [
            dict(key=self.decode(k), type=attrs[2 * i].decode(), ttl=attrs[2 * i + 1])
            for i, k in enumerate(keys)
        ]

    @classmethod
    def decode(cls, value):
        if isinstance(value, bytes):
            try:
                return value.decode()
            except UnicodeDecodeError:
                return json_default(value)
        if isinstance(value, (set, list, tuple)):
            return [cls.decode(v) for v in value]
        if isinstance(value, dict):
            return [[cls.decode(k), cls.decode(v)] for k, v in value.items()]
        return value

    def command(self, argv):
        if (
            not isinstance(argv, list)
            or not argv
            or not all(isinstance(v, (str, int)) for v in argv)
        ):
            raise ValueError('示例：{"command":["GET","key"]}')
        allowed = {
            "GET",
            "MGET",
            "TYPE",
            "TTL",
            "PTTL",
            "EXISTS",
            "STRLEN",
            "HGET",
            "HMGET",
            "HSCAN",
            "LLEN",
            "LRANGE",
            "SCARD",
            "SSCAN",
            "ZCARD",
            "ZRANGE",
            "SCAN",
            "XLEN",
            "XRANGE",
            "DBSIZE",
            "PING",
        }
        name = str(argv[0]).upper()
        if name not in allowed:
            raise ValueError("此工作台仅提供只读 Redis 命令")
        return result(
            ["result"], [[self.decode(self.client.execute_command(name, *argv[1:]))]]
        )


class SearchDatabase(DocumentDatabase):
    group = "索引"

    def __init__(self, cfg):
        super().__init__(cfg)
        import requests

        self.session = requests.Session()
        if self.uri.username:
            self.session.auth = (
                unquote(self.uri.username),
                unquote(self.uri.password or ""),
            )
        host = self.uri.netloc.rsplit("@", 1)[-1]
        scheme = "http" if self.uri.scheme.endswith("+http") else "https"
        self.base = f"{scheme}://{host}" + self.uri.path.rstrip("/")

    def api(self, method, path, **kwargs):
        response = self.session.request(
            method, self.base + path, timeout=25, allow_redirects=False, **kwargs
        )
        response.raise_for_status()
        return response.json()

    def ping(self):
        self.api("GET", "/")

    def names(self):
        return [
            idx["index"]
            for idx in self.api(
                "GET", "/_cat/indices", params={"format": "json", "h": "index"}
            )
        ]

    def fetch(self, table, where, sort, asc, offset, limit):
        from urllib.parse import quote

        if not table or table.startswith("_") or "/" in table or table in {".", ".."}:
            raise ValueError("无效索引名")
        body = {"query": where or {"match_all": {}}, "from": offset, "size": limit}
        if sort:
            body["sort"] = [{sort: "asc" if asc else "desc"}]
        return self.api("POST", "/" + quote(table, safe="") + "/_search", json=body)[
            "hits"
        ]["hits"]


class DynamoDatabase(DocumentDatabase):
    group = "数据表"

    def __init__(self, cfg):
        super().__init__(cfg)
        import boto3

        self.resource = boto3.resource("dynamodb", region_name=self.uri.hostname)

    def ping(self):
        self.resource.meta.client.list_tables(Limit=1)

    def names(self):
        return [t.name for t in self.resource.tables.all()]

    def fetch(self, table, where, sort, asc, offset, limit):
        from boto3.dynamodb.conditions import Attr

        if sort:
            raise ValueError("DynamoDB Scan 不提供排序")
        options = {"Limit": min(1000, offset + limit)}
        for key, value in json.loads(
            json.dumps(where), parse_float=decimal.Decimal
        ).items():
            eq = Attr(key).eq(value)
            options["FilterExpression"] = (
                options["FilterExpression"] & eq
                if "FilterExpression" in options
                else eq
            )

        def scan():
            while True:
                part = self.resource.Table(table).scan(**options)
                yield from part["Items"]
                if not part.get("LastEvaluatedKey"):
                    break
                options["ExclusiveStartKey"] = part["LastEvaluatedKey"]

        return list(itertools.islice(scan(), offset, offset + limit))


class FirestoreDatabase(DocumentDatabase):
    def __init__(self, cfg):
        super().__init__(cfg)
        from google.cloud import firestore

        self.client = firestore.Client(project=self.uri.hostname, database=self.db)

    def names(self):
        return [c.id for c in self.client.collections()]

    def fetch(self, table, where, sort, asc, offset, limit):
        from google.cloud.firestore_v1.base_query import FieldFilter

        query = self.client.collection(table)
        for k, v in where.items():
            query = query.where(filter=FieldFilter(k, "==", v))
        if sort:
            query = query.order_by(sort, direction="ASCENDING" if asc else "DESCENDING")
        return [
            dict(path=doc.reference.path, fields=doc.to_dict())
            for doc in query.offset(offset).limit(limit).stream()
        ]


class CosmosDatabase(DocumentDatabase):
    def __init__(self, cfg):
        super().__init__(cfg)
        from azure.cosmos import CosmosClient
        from azure.identity import DefaultAzureCredential

        self.client = CosmosClient(
            "https://" + self.uri.netloc, credential=DefaultAzureCredential()
        )
        self.database = self.client.get_database_client(self.db)

    def names(self):
        return [item["id"] for item in self.database.list_containers()]

    def fetch(self, table, where, sort, asc, offset, limit):
        # Values are parameters. Property names are encoded as JSON strings.
        params = [{"name": f"@v{i}", "value": v} for i, v in enumerate(where.values())]
        cond = " AND ".join(f"c[{json.dumps(k)}] = @v{i}" for i, k in enumerate(where))
        sql = "SELECT * FROM c" + (" WHERE " + cond if cond else "")
        if sort:
            sql += " ORDER BY c[" + json.dumps(sort) + "] " + ("ASC" if asc else "DESC")
        sql += f" OFFSET {offset} LIMIT {limit}"
        return list(
            self.database.get_container_client(table).query_items(
                query=sql, parameters=params, enable_cross_partition_query=True
            )
        )


class NeoDatabase(DocumentDatabase):
    group = "节点标签"

    def __init__(self, cfg):
        super().__init__(cfg)
        from neo4j import GraphDatabase

        server = self.uri.netloc.rsplit("@", 1)[-1]
        auth = (
            (unquote(self.uri.username), unquote(self.uri.password or ""))
            if self.uri.username
            else None
        )
        self.client = GraphDatabase.driver(self.uri.scheme + "://" + server, auth=auth)

    def ping(self):
        self.client.verify_connectivity()

    def names(self):
        with self.client.session(database=self.db) as session:
            return [r[0] for r in session.run("CALL db.labels()")]

    def fetch(self, table, where, sort, asc, offset, limit):
        sql = (
            "MATCH (n) WHERE $label IN labels(n) AND all(k IN keys($filter) WHERE n[k]=$filter[k]) "
            "RETURN properties(n) AS document"
        )
        if sort:
            sql += " ORDER BY n[$sort] " + ("ASC" if asc else "DESC")
        with self.client.session(database=self.db) as session:
            return [
                r["document"]
                for r in session.run(
                    sql + " SKIP $skip LIMIT $limit",
                    label=table,
                    filter=where,
                    sort=sort,
                    skip=offset,
                    limit=limit,
                )
            ]


class CassandraDatabase(DocumentDatabase):
    group = "数据表"

    def __init__(self, cfg):
        super().__init__(cfg)
        from cassandra.auth import PlainTextAuthProvider
        from cassandra.cluster import Cluster
        from cassandra.query import dict_factory

        auth = (
            PlainTextAuthProvider(
                unquote(self.uri.username), unquote(self.uri.password or "")
            )
            if self.uri.username
            else None
        )
        self.cluster = Cluster(
            [self.uri.hostname], port=self.uri.port or 9042, auth_provider=auth
        )
        self.session = self.cluster.connect(self.db)
        self.session.row_factory = dict_factory

    def databases(self):
        return sorted(self.cluster.metadata.keyspaces)

    def names(self):
        return list(self.cluster.metadata.keyspaces[self.db].tables)

    def fetch(self, table, where, sort, asc, offset, limit):
        def ident(name):
            return '"' + name.replace('"', '""') + '"'

        sql = "SELECT * FROM " + ident(self.db) + "." + ident(table)
        if where:
            sql += " WHERE " + " AND ".join(ident(k) + "=%s" for k in where)
        if sort:
            sql += " ORDER BY " + ident(sort) + (" ASC" if asc else " DESC")
        rows = self.session.execute(
            sql + " LIMIT " + str(offset + limit), tuple(where.values())
        )
        return list(itertools.islice(rows, offset, offset + limit))
