//! Finding an element in the page, and reading it.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::ambiguous_selector::{
    AMBIGUOUS_CANDIDATE_LIMIT, AmbiguousSelectorError, parse_selector_candidates,
};
use crate::capture_bounds::Point;
use crate::driver::PageDriver;
use crate::error::DriverError;
use crate::evaluate::{EvaluateOptions, EvaluationError, threw};
use crate::js;
use crate::page::CommandError;
use crate::selector::{
    QueryAllFields, SelectorKind, SelectorMatch, actionable_matches_expression,
    parse_selector_spec, selector_all_expression, selector_expression,
};
use crate::started::Started;

/// The protocol's number for an element. It holds until the next CSS selector is looked up, which numbers
/// every element again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct NodeId(i64);

impl NodeId {
    /// The protocol answers 0 for no element.
    fn from_reply(reply: &Value) -> Option<Self> {
        reply["nodeId"].as_i64().filter(|id| *id != 0).map(Self)
    }
}

/// An element's four boxes, each as the corners x0, y0 to x3, y3 from the top left, clockwise.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BoxModel {
    #[serde(default, serialize_with = "js::serialize_all")]
    pub content: Vec<f64>,
    #[serde(default, serialize_with = "js::serialize_all")]
    pub padding: Vec<f64>,
    #[serde(default, serialize_with = "js::serialize_all")]
    pub border: Vec<f64>,
    #[serde(default, serialize_with = "js::serialize_all")]
    pub margin: Vec<f64>,
    #[serde(default, serialize_with = "js::serialize")]
    pub width: f64,
    #[serde(default, serialize_with = "js::serialize")]
    pub height: f64,
    /// Whatever else the browser said, which goes to the agent too.
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

impl BoxModel {
    /// The middle of the content box, or `None` when the page left out its corners.
    #[must_use]
    pub fn center(&self) -> Option<Point> {
        let corners = &self.content;
        if corners.len() < 8 {
            return None;
        }
        Some(Point {
            x: f64::midpoint(corners[0], corners[4]),
            y: f64::midpoint(corners[1], corners[5]),
        })
    }
}

/// The page's viewport and size, in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LayoutMetrics {
    #[serde(serialize_with = "js::serialize")]
    pub viewport_width: f64,
    #[serde(serialize_with = "js::serialize")]
    pub viewport_height: f64,
    #[serde(serialize_with = "js::serialize")]
    pub device_scale_factor: f64,
    /// The whole document, as a full-page screenshot takes it.
    #[serde(serialize_with = "js::serialize")]
    pub content_width: f64,
    #[serde(serialize_with = "js::serialize")]
    pub content_height: f64,
}

impl PageDriver {
    /// Looks up the first match, for a caller that reads one element more than once.
    pub fn resolve_selector(
        &self,
        selector: &str,
    ) -> Started<Result<Option<NodeId>, CommandError>> {
        let selector = selector.to_owned();
        self.run(|driver| async move { driver.find(&selector).await })
    }

    /// The first match in document order.
    async fn find(&self, selector: &str) -> Result<Option<NodeId>, CommandError> {
        let spec = parse_selector_spec(selector);
        if spec.kind == SelectorKind::Css {
            let document = self.document().await?;
            let params = json!({ "nodeId": document["root"]["nodeId"], "selector": spec.value });
            let found = self.send("DOM.querySelector", Some(params)).await?;
            return Ok(NodeId::from_reply(&found));
        }
        let evaluated = self.evaluate_object(&selector_expression(&spec)).await?;
        if threw(&evaluated) || evaluated["result"]["subtype"] == "null" {
            return Ok(None);
        }
        let Some(object_id) = object_id(&evaluated) else {
            return Ok(None);
        };
        let node = self.node_of(object_id).await;
        self.release(object_id).await;
        node
    }

    /// The one element an action takes.
    ///
    /// For [`SelectorMatch::Only`] the page counts the matches a user could act on, and hands back the element
    /// itself when there is one. The selector is not looked up again, because its first match can be a hidden
    /// duplicate earlier in the document.
    pub(crate) async fn find_target(
        &self,
        selector: &str,
        which: SelectorMatch,
    ) -> Result<Option<NodeId>, DriverError> {
        if which == SelectorMatch::First {
            return Ok(self.find(selector).await?);
        }
        let expression = actionable_matches_expression(
            &parse_selector_spec(selector),
            AMBIGUOUS_CANDIDATE_LIMIT,
        );
        let evaluated = self.evaluate_object(&expression).await?;
        let Some(object_id) = object_id(&evaluated) else {
            // One the page cannot evaluate fails the way a first match would.
            return if threw(&evaluated) {
                Ok(self.find(selector).await?)
            } else {
                Ok(None)
            };
        };
        let target = self.target_of(selector, &evaluated, object_id).await;
        self.release(object_id).await;
        target
    }

    /// What the counting expression answered with, told apart.
    async fn target_of(
        &self,
        selector: &str,
        evaluated: &Value,
        object_id: &str,
    ) -> Result<Option<NodeId>, DriverError> {
        if threw(evaluated) {
            return Ok(self.find(selector).await?);
        }
        if evaluated["result"]["subtype"] == "node" {
            // The protocol numbers an element only once it holds the document.
            self.document().await?;
            return Ok(self.node_of(object_id).await?);
        }
        let params = json!({
            "objectId": object_id,
            "functionDeclaration": "function () { return this; }",
            "returnByValue": true,
        });
        let described = self.send("Runtime.callFunctionOn", Some(params)).await?;
        let ambiguity = &described["result"]["value"];
        // Two or more refuse even when none of them could be described. Taking the first is the silent pick
        // this exists to stop.
        if let Some(total) = ambiguity["total"].as_f64().filter(|total| *total >= 2.0) {
            return Err(Box::new(AmbiguousSelectorError {
                selector: selector.to_owned(),
                total,
                candidates: parse_selector_candidates(ambiguity.get("candidates")),
            })
            .into());
        }
        Ok(self.find(selector).await?)
    }

    async fn document(&self) -> Result<Value, CommandError> {
        self.send("DOM.getDocument", Some(json!({ "depth": 0 })))
            .await
    }

    /// Evaluates to an object that stays in the page.
    async fn evaluate_object(&self, expression: &str) -> Result<Value, CommandError> {
        let params = json!({ "expression": expression, "returnByValue": false });
        self.send("Runtime.evaluate", Some(params)).await
    }

    async fn node_of(&self, object_id: &str) -> Result<Option<NodeId>, CommandError> {
        let params = json!({ "objectId": object_id });
        let node = self.send("DOM.requestNode", Some(params)).await?;
        Ok(NodeId::from_reply(&node))
    }

    /// Lets go of an object in the page. A miss keeps it alive until the page navigates.
    async fn release(&self, object_id: &str) {
        let params = json!({ "objectId": object_id });
        // One that stays goes when the page navigates.
        let _ = self.send("Runtime.releaseObject", Some(params)).await;
    }

    /// Measures every match in one trip. The value is a [`QueryAllResult`](crate::types::QueryAllResult).
    pub fn query_all(
        &self,
        selector: &str,
        fields: &QueryAllFields,
    ) -> Started<Result<Value, EvaluationError>> {
        let expression = selector_all_expression(&parse_selector_spec(selector), fields);
        self.evaluate(&expression, EvaluateOptions::default())
    }

    /// The first match's HTML, or `None` when nothing matches.
    pub fn outer_html(&self, selector: &str) -> Started<Result<Option<String>, CommandError>> {
        let selector = selector.to_owned();
        self.run(|driver| async move {
            match driver.find(&selector).await? {
                Some(node) => driver.html_of(node).await,
                None => Ok(None),
            }
        })
    }

    pub fn outer_html_of(&self, node: NodeId) -> Started<Result<Option<String>, CommandError>> {
        self.run(move |driver| async move { driver.html_of(node).await })
    }

    async fn html_of(&self, node: NodeId) -> Result<Option<String>, CommandError> {
        let params = json!({ "nodeId": node });
        let reply = self.send("DOM.getOuterHTML", Some(params)).await?;
        Ok(reply["outerHTML"].as_str().map(str::to_owned))
    }

    /// The first match's boxes, or `None` when nothing matches or it is not laid out.
    pub fn bounding_box(&self, selector: &str) -> Started<Result<Option<BoxModel>, CommandError>> {
        let selector = selector.to_owned();
        self.run(|driver| async move {
            Ok(match driver.find(&selector).await? {
                Some(node) => driver.box_of(node).await,
                None => None,
            })
        })
    }

    pub fn bounding_box_of(&self, node: NodeId) -> Started<Option<BoxModel>> {
        self.run(move |driver| async move { driver.box_of(node).await })
    }

    pub(crate) async fn box_of(&self, node: NodeId) -> Option<BoxModel> {
        let params = json!({ "nodeId": node });
        let mut reply = self.send("DOM.getBoxModel", Some(params)).await.ok()?;
        serde_json::from_value(reply.get_mut("model")?.take()).ok()
    }

    /// The first match's computed style, or `None` when nothing matches or the page will not say.
    pub fn computed_style(
        &self,
        selector: &str,
    ) -> Started<Result<Option<IndexMap<String, String>>, CommandError>> {
        let selector = selector.to_owned();
        self.run(|driver| async move {
            let Some(node) = driver.find(&selector).await? else {
                return Ok(None);
            };
            let params = json!({ "nodeId": node });
            let reply = driver
                .send("CSS.getComputedStyleForNode", Some(params))
                .await;
            Ok(reply.ok().and_then(|reply| {
                let entries = reply["computedStyle"].as_array()?;
                let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
                Some(
                    entries
                        .iter()
                        .map(|entry| (text(&entry["name"]), text(&entry["value"])))
                        .collect(),
                )
            }))
        })
    }

    /// The page as assistive technology sees it, in the protocol's own shape.
    pub fn accessibility_tree(&self) -> Started<Option<Value>> {
        self.run(
            |driver| async move { driver.send("Accessibility.getFullAXTree", None).await.ok() },
        )
    }

    /// The page's viewport, density and size, or `None` when it will not say.
    pub fn layout_metrics(&self) -> Started<Option<LayoutMetrics>> {
        self.run(|driver| async move { driver.read_layout_metrics().await })
    }

    pub(crate) async fn read_layout_metrics(&self) -> Option<LayoutMetrics> {
        let metrics = self.send("Page.getLayoutMetrics", None).await.ok()?;
        // An older browser has only the second name.
        let viewport = metrics
            .get("cssLayoutViewport")
            .or(metrics.get("layoutViewport"))?;
        let content = metrics.get("cssContentSize").or(metrics.get("contentSize"));
        let params = json!({ "expression": "window.devicePixelRatio", "returnByValue": true });
        let ratio = self.send("Runtime.evaluate", Some(params)).await.ok()?;
        let viewport_width = viewport["clientWidth"].as_f64()?;
        let viewport_height = viewport["clientHeight"].as_f64()?;
        let content_side = |name: &str, otherwise: f64| {
            content
                .and_then(|content| content[name].as_f64())
                .unwrap_or(otherwise)
        };
        Some(LayoutMetrics {
            viewport_width,
            viewport_height,
            device_scale_factor: ratio["result"]["value"].as_f64().unwrap_or(1.0),
            content_width: content_side("width", viewport_width),
            content_height: content_side("height", viewport_height),
        })
    }
}

/// The page's handle for what an evaluate answered with.
fn object_id(evaluated: &Value) -> Option<&str> {
    evaluated["result"]["objectId"]
        .as_str()
        .filter(|object_id| !object_id.is_empty())
}
