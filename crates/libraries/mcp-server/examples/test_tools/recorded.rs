//! Builds the schemas and tools `fixtures/record.ts` recorded, through the crate's own builders.

use kangentic_mcp_server::schema::{
    ArraySchema, NumberSchema, ObjectSchema, Pattern, Schema, SchemaExt, StringSchema, array,
    boolean, literals, number, object, one_of, record, string, union, unknown,
};
use kangentic_mcp_server::{Access, Definition, ToolResult, Tools};
use serde_json::Value;

/// Applies a tree's checks, each with its own message, through the builder's methods.
macro_rules! with_checks {
    ($start:expr, $tree:expr, $($name:literal => $apply:expr),+ $(,)?) => {{
        let mut schema = $start;
        if let Some(message) = $tree["message"].as_str() {
            schema = schema.message(message);
        }
        for check in $tree["checks"].as_array().into_iter().flatten() {
            schema = match check["check"].as_str().unwrap() {
                $($name => $apply(schema, check),)+
                other => panic!("no check {other}"),
            };
            if let Some(message) = check["message"].as_str() {
                schema = schema.message(message);
            }
        }
        Schema::from(schema)
    }};
}

fn length(check: &Value) -> u64 {
    check["value"].as_u64().unwrap()
}

fn bound(check: &Value) -> f64 {
    check["value"].as_f64().unwrap()
}

fn text(check: &Value) -> &str {
    check["value"].as_str().unwrap()
}

fn pattern(check: &Value) -> Pattern {
    Pattern::new(text(check), check["flags"].as_str().unwrap_or_default()).unwrap()
}

fn object_of(tree: &Value) -> ObjectSchema {
    let members = tree["shape"].as_object().unwrap().iter();
    let schema = members.fold(object(), |schema, (key, member)| {
        schema.field(key, build(member))
    });
    let schema = match &tree["rest"] {
        Value::Null => schema,
        Value::String(_) => schema.strict(),
        rest => schema.catchall(build(rest)),
    };
    match tree["message"].as_str() {
        Some(message) => schema.message(message),
        None => schema,
    }
}

/// The schema a recorded tree describes.
pub fn build(tree: &Value) -> Schema {
    let inner = || build(&tree["inner"]);
    let worded = |schema: Schema| match tree["message"].as_str() {
        Some(message) => schema.message(message),
        None => schema,
    };
    let values = || tree["values"].as_array().unwrap().iter();
    let schema = match tree["kind"].as_str().unwrap() {
        "string" => with_checks!(string(), tree,
            "min" => |schema: StringSchema, check| schema.min(length(check)),
            "max" => |schema: StringSchema, check| schema.max(length(check)),
            "length" => |schema: StringSchema, check| schema.length(length(check)),
            "trim" => |schema: StringSchema, _| schema.trim(),
            "url" => |schema: StringSchema, _| schema.url(),
            "regex" => |schema: StringSchema, check| schema.regex(pattern(check)),
            "startsWith" => |schema: StringSchema, check| schema.starts_with(text(check)),
            "endsWith" => |schema: StringSchema, check| schema.ends_with(text(check)),
        ),
        "number" => with_checks!(number(), tree,
            "min" => |schema: NumberSchema, check| schema.min(bound(check)),
            "max" => |schema: NumberSchema, check| schema.max(bound(check)),
            "gt" => |schema: NumberSchema, check| schema.greater_than(bound(check)),
            "lt" => |schema: NumberSchema, check| schema.less_than(bound(check)),
            "positive" => |schema: NumberSchema, _| schema.positive(),
            "int" => |schema: NumberSchema, _| schema.int(),
            "multipleOf" => |schema: NumberSchema, check| schema.multiple_of(bound(check)),
        ),
        "array" => with_checks!(array(build(&tree["element"])), tree,
            "min" => |schema: ArraySchema, check| schema.min(length(check)),
            "max" => |schema: ArraySchema, check| schema.max(length(check)),
            "length" => |schema: ArraySchema, check| schema.length(length(check)),
        ),
        "boolean" => worded(boolean()),
        "unknown" => unknown(),
        "enum" => worded(one_of(values().map(|value| value.as_str().unwrap()))),
        "literal" => worded(literals(values().cloned())),
        "record" => worded(record(build(&tree["key"]), build(&tree["element"]))),
        "union" => worded(union(tree["options"].as_array().unwrap().iter().map(build))),
        "optional" => inner().optional(),
        "nullable" => inner().nullable(),
        "default" => inner().default_to(tree["value"].clone()),
        "catch" => inner().catch(tree["value"].clone()),
        "object" => object_of(tree).into(),
        other => panic!("no kind {other}"),
    };
    match tree["description"].as_str() {
        Some(description) => schema.describe(description),
        None => schema,
    }
}

/// One of the app's own servers. Its tools say everything about themselves, and do nothing.
pub fn app_server(instructions: &str, tools: &Value) -> Tools {
    let mut server = Tools::new(instructions);
    for tool in tools.as_array().unwrap() {
        let access = if tool["isReadOnly"] == true {
            Access::ReadOnly
        } else {
            Access::Mutating
        };
        let mut definition = Definition::new(tool["name"].as_str().unwrap())
            .description(tool["description"].as_str().unwrap())
            .access(access);
        if let Some(arguments) = tool.get("arguments") {
            definition = definition.arguments(object_of(arguments));
        }
        if tool["isAlwaysLoaded"] == true {
            definition = definition.always_loaded();
        }
        server
            .add(definition.run(|_| async { Ok(ToolResult::text("done")) }))
            .unwrap();
    }
    server
}
