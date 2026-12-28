//! The tools `testServer` in `fixtures/record.ts` registers, one for one.

use kangentic_mcp_server::schema::{ObjectSchema, SchemaExt, number, object, one_of, string};
use kangentic_mcp_server::{
    Access, Content, Definition, ResourceLink, Tool, ToolFailure, ToolResult, Tools,
};
use serde_json::{Map, Value, json};

fn input() -> ObjectSchema {
    object()
        .field("text", string().describe("Any text."))
        .field("count", number().int().min(0).max(5).optional())
        .field("kind", one_of(["a", "b"]).default_to("a"))
}

fn members(value: Value) -> Option<Map<String, Value>> {
    value.as_object().cloned()
}

fn answering(name: &str, result: ToolResult) -> Tool {
    Definition::new(name)
        .description(format!("Answers with {name}."))
        .arguments(input())
        .access(Access::ReadOnly)
        .run(move |_| {
            let result = result.clone();
            async move { Ok(result) }
        })
}

pub fn all() -> Tools {
    let text = ToolResult::text;
    let link = ResourceLink {
        uri: "file:///a.png".to_owned(),
        name: "a.png".to_owned(),
        title: Some("A".to_owned()),
        description: Some("A file.".to_owned()),
        mime_type: Some("image/png".to_owned()),
    };
    let image = Content::Image {
        data: "aGk=".to_owned(),
        mime_type: "image/png".to_owned(),
    };
    let of = |content: Content| ToolResult {
        content: vec![content],
        ..ToolResult::default()
    };
    let results = [
        ("text", text("hello".to_owned())),
        ("failed", ToolResult::error("no")),
        (
            "not_failed",
            ToolResult {
                is_error: Some(false),
                ..text("yes".to_owned())
            },
        ),
        ("image", of(image)),
        ("link", of(Content::Link(link))),
        (
            "structured",
            ToolResult {
                structured: members(json!({ "b": 1, "a": [true, null] })),
                ..text("{}".to_owned())
            },
        ),
        (
            "meta",
            ToolResult {
                meta: members(json!({ "note": "n" })),
                ..text("x".to_owned())
            },
        ),
        ("empty", ToolResult::default()),
        ("big", text("\u{e9}".repeat(2000))),
    ];
    let mut tools = Tools::new("Test tools.");
    let others =
        [
            Definition::new("throws")
                .description("Throws.")
                .arguments(object())
                .access(Access::Mutating)
                .run(|_| async { Err(ToolFailure::new("the tool broke")) }),
            Definition::new("bare")
                .title("Bare")
                .always_loaded()
                .run(|_| async { Ok(ToolResult::text("bare")) }),
            Definition::new("echo")
                .description("Echo.")
                .arguments(input())
                .run(|call| async move {
                    Ok(ToolResult::text(Value::Object(call.arguments).to_string()))
                }),
        ];
    for tool in results
        .into_iter()
        .map(|(name, result)| answering(name, result))
        .chain(others)
    {
        // The names above differ, and a test reads the list back.
        let _ = tools.add(tool);
    }
    tools
}
