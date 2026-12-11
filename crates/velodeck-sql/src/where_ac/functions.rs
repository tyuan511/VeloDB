use velodeck_core::{i18n::tr, DbDriver};

#[derive(Clone, Copy)]
pub(super) struct WhereFnSpec {
    pub label: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    pub doc_zh: &'static str,
    pub doc_en: &'static str,
    pub template: &'static str,
    /// Used when the table has exactly one detected JSON column (substitutes `{col}`).
    pub json_col_template: Option<&'static str>,
}

const MYSQL_FUNCTIONS: &[WhereFnSpec] = &[
    WhereFnSpec {
        label: "JSON_EXTRACT(col, '$.path')",
        name: "JSON_EXTRACT",
        category: "JSON fn",
        doc_zh: "提取 JSON 字段值",
        doc_en: "Extract JSON field value",
        template: "JSON_EXTRACT(|, '$.')",
        json_col_template: Some("JSON_EXTRACT({col}, '$.|')"),
    },
    WhereFnSpec {
        label: "JSON_UNQUOTE(JSON_EXTRACT(col, '$.path'))",
        name: "JSON_UNQUOTE",
        category: "JSON fn",
        doc_zh: "提取并去除 JSON 字符串引号",
        doc_en: "Extract unquoted JSON string",
        template: "JSON_UNQUOTE(JSON_EXTRACT(|, '$.'))",
        json_col_template: Some("JSON_UNQUOTE(JSON_EXTRACT({col}, '$.|'))"),
    },
    WhereFnSpec {
        label: "JSON_VALUE(col, '$.path')",
        name: "JSON_VALUE",
        category: "JSON fn",
        doc_zh: "提取 JSON 标量值",
        doc_en: "Extract scalar JSON value",
        template: "JSON_VALUE(|, '$.')",
        json_col_template: Some("JSON_VALUE({col}, '$.|')"),
    },
    WhereFnSpec {
        label: "JSON_CONTAINS(col, target)",
        name: "JSON_CONTAINS",
        category: "JSON fn",
        doc_zh: "判断 JSON 是否包含指定值",
        doc_en: "Check if JSON contains value",
        template: "JSON_CONTAINS(|, '')",
        json_col_template: Some("JSON_CONTAINS({col}, '|')"),
    },
    WhereFnSpec {
        label: "JSON_CONTAINS_PATH(col, 'one', '$.path')",
        name: "JSON_CONTAINS_PATH",
        category: "JSON fn",
        doc_zh: "判断 JSON 路径是否存在",
        doc_en: "Check if JSON path exists",
        template: "JSON_CONTAINS_PATH(|, 'one', '$.')",
        json_col_template: Some("JSON_CONTAINS_PATH({col}, 'one', '$.|')"),
    },
    WhereFnSpec {
        label: "JSON_LENGTH(col)",
        name: "JSON_LENGTH",
        category: "JSON fn",
        doc_zh: "获取 JSON 数组或对象长度",
        doc_en: "Length of JSON array or object",
        template: "JSON_LENGTH(|)",
        json_col_template: Some("JSON_LENGTH({col}|)"),
    },
    WhereFnSpec {
        label: "JSON_TYPE(col)",
        name: "JSON_TYPE",
        category: "JSON fn",
        doc_zh: "获取 JSON 值类型",
        doc_en: "Get JSON value type",
        template: "JSON_TYPE(|)",
        json_col_template: Some("JSON_TYPE({col}|)"),
    },
    WhereFnSpec {
        label: "FIND_IN_SET(val, col)",
        name: "FIND_IN_SET",
        category: "String fn",
        doc_zh: "在逗号分隔字符串中查找",
        doc_en: "Find value in comma-separated list",
        template: "FIND_IN_SET(|, )",
        json_col_template: None,
    },
    WhereFnSpec {
        label: "IFNULL(expr, fallback)",
        name: "IFNULL",
        category: "Null fn",
        doc_zh: "NULL 时返回默认值",
        doc_en: "Return fallback when NULL",
        template: "IFNULL(|, )",
        json_col_template: None,
    },
    WhereFnSpec {
        label: "DATE(expr)",
        name: "DATE",
        category: "Date fn",
        doc_zh: "提取日期部分",
        doc_en: "Extract date part",
        template: "DATE(|)",
        json_col_template: None,
    },
    WhereFnSpec {
        label: "NOW()",
        name: "NOW",
        category: "Date fn",
        doc_zh: "当前日期时间",
        doc_en: "Current timestamp",
        template: "NOW()|",
        json_col_template: None,
    },
];

const POSTGRES_FUNCTIONS: &[WhereFnSpec] = &[
    WhereFnSpec {
        label: "jsonb_extract_path_text(col, 'key')",
        name: "jsonb_extract_path_text",
        category: "JSON fn",
        doc_zh: "提取 JSONB 路径文本值",
        doc_en: "Extract JSONB path as text",
        template: "jsonb_extract_path_text(|, '')",
        json_col_template: Some("jsonb_extract_path_text({col}, '|')"),
    },
    WhereFnSpec {
        label: "json_extract_path_text(col, 'key')",
        name: "json_extract_path_text",
        category: "JSON fn",
        doc_zh: "提取 JSON 路径文本值",
        doc_en: "Extract JSON path as text",
        template: "json_extract_path_text(|, '')",
        json_col_template: Some("json_extract_path_text({col}, '|')"),
    },
    WhereFnSpec {
        label: "jsonb_array_length(col)",
        name: "jsonb_array_length",
        category: "JSON fn",
        doc_zh: "获取 JSONB 数组长度",
        doc_en: "Length of JSONB array",
        template: "jsonb_array_length(|)",
        json_col_template: Some("jsonb_array_length({col}|)"),
    },
    WhereFnSpec {
        label: "jsonb_typeof(col)",
        name: "jsonb_typeof",
        category: "JSON fn",
        doc_zh: "获取 JSONB 值类型",
        doc_en: "Get JSONB value type",
        template: "jsonb_typeof(|)",
        json_col_template: Some("jsonb_typeof({col}|)"),
    },
    WhereFnSpec {
        label: "DATE(expr)",
        name: "DATE",
        category: "Date fn",
        doc_zh: "提取日期部分",
        doc_en: "Extract date part",
        template: "DATE(|)",
        json_col_template: None,
    },
    WhereFnSpec {
        label: "NOW()",
        name: "NOW",
        category: "Date fn",
        doc_zh: "当前日期时间",
        doc_en: "Current timestamp",
        template: "NOW()|",
        json_col_template: None,
    },
];

const SQLITE_FUNCTIONS: &[WhereFnSpec] = &[
    WhereFnSpec {
        label: "json_extract(col, '$.path')",
        name: "json_extract",
        category: "JSON fn",
        doc_zh: "提取 JSON 字段值",
        doc_en: "Extract JSON field value",
        template: "json_extract(|, '$.')",
        json_col_template: Some("json_extract({col}, '$.|')"),
    },
    WhereFnSpec {
        label: "json_type(col, '$.path')",
        name: "json_type",
        category: "JSON fn",
        doc_zh: "获取 JSON 值类型",
        doc_en: "Get JSON value type",
        template: "json_type(|, '$.')",
        json_col_template: Some("json_type({col}, '$.|')"),
    },
    WhereFnSpec {
        label: "json_array_length(col)",
        name: "json_array_length",
        category: "JSON fn",
        doc_zh: "获取 JSON 数组长度",
        doc_en: "Length of JSON array",
        template: "json_array_length(|)",
        json_col_template: Some("json_array_length({col}|)"),
    },
    WhereFnSpec {
        label: "IFNULL(expr, fallback)",
        name: "IFNULL",
        category: "Null fn",
        doc_zh: "NULL 时返回默认值",
        doc_en: "Return fallback when NULL",
        template: "IFNULL(|, )",
        json_col_template: None,
    },
    WhereFnSpec {
        label: "DATE(expr)",
        name: "DATE",
        category: "Date fn",
        doc_zh: "提取日期",
        doc_en: "Extract date",
        template: "DATE(|)",
        json_col_template: None,
    },
    WhereFnSpec {
        label: "DATETIME(expr)",
        name: "DATETIME",
        category: "Date fn",
        doc_zh: "格式化日期时间",
        doc_en: "Format datetime",
        template: "DATETIME(|)",
        json_col_template: None,
    },
];

const CLICKHOUSE_FUNCTIONS: &[WhereFnSpec] = &[
    WhereFnSpec {
        label: "JSONExtractString(col, 'key')",
        name: "JSONExtractString",
        category: "JSON fn",
        doc_zh: "从 JSON 提取字符串字段",
        doc_en: "Extract string from JSON",
        template: "JSONExtractString(|, '')",
        json_col_template: Some("JSONExtractString({col}, '|')"),
    },
    WhereFnSpec {
        label: "JSONExtractInt(col, 'key')",
        name: "JSONExtractInt",
        category: "JSON fn",
        doc_zh: "从 JSON 提取整数字段",
        doc_en: "Extract integer from JSON",
        template: "JSONExtractInt(|, '')",
        json_col_template: Some("JSONExtractInt({col}, '|')"),
    },
    WhereFnSpec {
        label: "JSONExtractFloat(col, 'key')",
        name: "JSONExtractFloat",
        category: "JSON fn",
        doc_zh: "从 JSON 提取浮点数字段",
        doc_en: "Extract float from JSON",
        template: "JSONExtractFloat(|, '')",
        json_col_template: Some("JSONExtractFloat({col}, '|')"),
    },
    WhereFnSpec {
        label: "JSONExtractBool(col, 'key')",
        name: "JSONExtractBool",
        category: "JSON fn",
        doc_zh: "从 JSON 提取布尔字段",
        doc_en: "Extract boolean from JSON",
        template: "JSONExtractBool(|, '')",
        json_col_template: Some("JSONExtractBool({col}, '|')"),
    },
    WhereFnSpec {
        label: "JSONHas(col, 'key')",
        name: "JSONHas",
        category: "JSON fn",
        doc_zh: "判断 JSON 路径是否存在",
        doc_en: "Check if JSON key exists",
        template: "JSONHas(|, '')",
        json_col_template: Some("JSONHas({col}, '|')"),
    },
    WhereFnSpec {
        label: "JSONLength(col)",
        name: "JSONLength",
        category: "JSON fn",
        doc_zh: "获取 JSON 长度",
        doc_en: "Length of JSON array or object",
        template: "JSONLength(|)",
        json_col_template: Some("JSONLength({col}|)"),
    },
    WhereFnSpec {
        label: "toDate(expr)",
        name: "toDate",
        category: "Date fn",
        doc_zh: "转换为日期",
        doc_en: "Convert to Date",
        template: "toDate(|)",
        json_col_template: None,
    },
    WhereFnSpec {
        label: "now()",
        name: "now",
        category: "Date fn",
        doc_zh: "当前日期时间",
        doc_en: "Current timestamp",
        template: "now()|",
        json_col_template: None,
    },
];

const SQLSERVER_FUNCTIONS: &[WhereFnSpec] = &[
    WhereFnSpec {
        label: "JSON_VALUE(col, '$.path')",
        name: "JSON_VALUE",
        category: "JSON fn",
        doc_zh: "提取 JSON 标量值",
        doc_en: "Extract scalar JSON value",
        template: "JSON_VALUE(|, '$.')",
        json_col_template: Some("JSON_VALUE({col}, '$.|')"),
    },
    WhereFnSpec {
        label: "JSON_QUERY(col, '$.path')",
        name: "JSON_QUERY",
        category: "JSON fn",
        doc_zh: "提取 JSON 对象或数组",
        doc_en: "Extract JSON object or array",
        template: "JSON_QUERY(|, '$.')",
        json_col_template: Some("JSON_QUERY({col}, '$.|')"),
    },
    WhereFnSpec {
        label: "ISJSON(col)",
        name: "ISJSON",
        category: "JSON fn",
        doc_zh: "判断是否为合法 JSON",
        doc_en: "Check if valid JSON",
        template: "ISJSON(|)",
        json_col_template: Some("ISJSON({col}|)"),
    },
    WhereFnSpec {
        label: "ISNULL(expr, fallback)",
        name: "ISNULL",
        category: "Null fn",
        doc_zh: "NULL 时返回默认值",
        doc_en: "Return fallback when NULL",
        template: "ISNULL(|, )",
        json_col_template: None,
    },
    WhereFnSpec {
        label: "LEN(col)",
        name: "LEN",
        category: "String fn",
        doc_zh: "字符串长度",
        doc_en: "String length",
        template: "LEN(|)",
        json_col_template: None,
    },
    WhereFnSpec {
        label: "GETDATE()",
        name: "GETDATE",
        category: "Date fn",
        doc_zh: "当前日期时间",
        doc_en: "Current timestamp",
        template: "GETDATE()|",
        json_col_template: None,
    },
];

const COMMON_FUNCTIONS: &[WhereFnSpec] = &[
    WhereFnSpec {
        label: "COALESCE(expr, fallback)",
        name: "COALESCE",
        category: "Null fn",
        doc_zh: "返回首个非 NULL 值",
        doc_en: "First non-NULL value",
        template: "COALESCE(|, )",
        json_col_template: None,
    },
    WhereFnSpec {
        label: "LOWER(col)",
        name: "LOWER",
        category: "String fn",
        doc_zh: "转为小写",
        doc_en: "Convert to lowercase",
        template: "LOWER(|)",
        json_col_template: None,
    },
    WhereFnSpec {
        label: "UPPER(col)",
        name: "UPPER",
        category: "String fn",
        doc_zh: "转为大写",
        doc_en: "Convert to uppercase",
        template: "UPPER(|)",
        json_col_template: None,
    },
    WhereFnSpec {
        label: "TRIM(col)",
        name: "TRIM",
        category: "String fn",
        doc_zh: "去除首尾空白",
        doc_en: "Trim whitespace",
        template: "TRIM(|)",
        json_col_template: None,
    },
    WhereFnSpec {
        label: "LENGTH(col)",
        name: "LENGTH",
        category: "String fn",
        doc_zh: "字符串长度",
        doc_en: "String length",
        template: "LENGTH(|)",
        json_col_template: None,
    },
    WhereFnSpec {
        label: "SUBSTRING(col, pos, len)",
        name: "SUBSTRING",
        category: "String fn",
        doc_zh: "截取子串",
        doc_en: "Extract substring",
        template: "SUBSTRING(|, 1, )",
        json_col_template: None,
    },
    WhereFnSpec {
        label: "CONCAT(a, b)",
        name: "CONCAT",
        category: "String fn",
        doc_zh: "拼接字符串",
        doc_en: "Concatenate strings",
        template: "CONCAT(|, )",
        json_col_template: None,
    },
    WhereFnSpec {
        label: "CAST(expr AS type)",
        name: "CAST",
        category: "Type fn",
        doc_zh: "类型转换",
        doc_en: "Cast expression type",
        template: "CAST(| AS )",
        json_col_template: None,
    },
];

pub(super) fn driver_functions(driver: DbDriver) -> Vec<&'static WhereFnSpec> {
    let specific: &[WhereFnSpec] = if driver.is_mysql_family() {
        MYSQL_FUNCTIONS
    } else if driver.is_postgres() {
        POSTGRES_FUNCTIONS
    } else if driver == DbDriver::Sqlite {
        SQLITE_FUNCTIONS
    } else if driver == DbDriver::Clickhouse {
        CLICKHOUSE_FUNCTIONS
    } else if driver == DbDriver::Sqlserver {
        SQLSERVER_FUNCTIONS
    } else {
        &[]
    };

    let mut out: Vec<&'static WhereFnSpec> = Vec::with_capacity(specific.len() + COMMON_FUNCTIONS.len());
    out.extend(specific.iter());
    for f in COMMON_FUNCTIONS {
        if driver == DbDriver::Sqlserver && f.name == "LENGTH" {
            continue;
        }
        out.push(f);
    }
    out
}

pub(super) fn expand_fn_template(
    spec: &WhereFnSpec,
    sole_json_col: Option<&str>,
) -> (String, usize, bool) {
    let raw = match (spec.json_col_template, sole_json_col) {
        (Some(tpl), Some(col)) => tpl.replace("{col}", col),
        _ => spec.template.to_string(),
    };
    let cursor = raw.find('|').unwrap_or(raw.len());
    let text = raw.replacen('|', "", 1);
    let auto_retrigger = spec.name != "NOW" && spec.name != "now" && spec.name != "GETDATE";
    (text, cursor, auto_retrigger)
}

pub(super) fn fn_doc(spec: &WhereFnSpec) -> &'static str {
    tr(spec.doc_zh, spec.doc_en)
}
