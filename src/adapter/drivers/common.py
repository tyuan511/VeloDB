import base64
import datetime
import decimal
import itertools
import json
import os
import sys
import time
from urllib.parse import unquote, urlsplit, urlunsplit

MAX_ROWS = 10000


def json_default(value):
    if isinstance(value, bytes):
        return {"$binary": base64.b64encode(value).decode("ascii")}
    if isinstance(value, (datetime.datetime, datetime.date, datetime.time)):
        return value.isoformat()
    if isinstance(value, decimal.Decimal):
        return str(value)
    return str(value)


def cell(value):
    if value is None or isinstance(value, str):
        return value
    return json.dumps(value, ensure_ascii=False, default=json_default)


def column(name, datatype, pk=False, nullable=True, default=None):
    return dict(
        name=name,
        data_type=datatype,
        is_pk=pk,
        nullable=nullable,
        default_expr=default,
        fk_table=None,
        fk_column=None,
        comment=None,
        enum_values=[],
    )


def table_structure(schema, table, columns, ddl="", indexes=None, constraints=None):
    return dict(
        schema=schema,
        table=table,
        columns=columns,
        ddl=ddl,
        indexes=indexes or [],
        constraints=constraints or [],
    )


def result(names, rows, affected=0, message=None):
    return dict(
        columns=list(names),
        column_types=[""] * len(names),
        rows=[[cell(v) for v in row] for row in rows],
        affected_rows=affected,
        elapsed_ms=0,
        message=message or f"返回 {len(rows)} 行",
    )


def page(rows, limit, offset):
    more = len(rows) > limit
    return dict(
        rows=rows[:limit],
        has_more=more,
        total_estimate=offset + len(rows),
        elapsed_ms=0,
    )


def window(args):
    limit, offset = int(args.get("limit", 100)), int(args.get("offset", 0))
    if not 0 <= limit <= MAX_ROWS or offset < 0:
        raise ValueError(f"limit 取值为 0–{MAX_ROWS}，offset 必须非负")
    return limit, offset


def objects(schemas, schema, tables, views=(), group="数据表"):
    groups = {}
    for names, kind, label in [(tables, "Table", group), (views, "View", "视图")]:
        items = [
            dict(name=n, schema=schema, object_type=kind, meta="")
            for n in sorted(names)
        ]
        if items:
            groups[label] = items
    return dict(schemas=schemas, groups=groups)
