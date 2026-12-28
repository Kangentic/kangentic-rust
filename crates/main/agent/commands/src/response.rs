//! What a command answers.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `CommandResponse`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandResponse {
    pub success: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub picture: Option<Picture>,
}

/// A picture that goes with an answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Picture {
    pub base64: String,
    pub mime_type: PictureType,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PictureType {
    #[serde(rename = "image/png")]
    Png,
    #[serde(rename = "image/jpeg")]
    Jpeg,
}

impl CommandResponse {
    const EMPTY: Self = Self {
        success: true,
        data: None,
        error: None,
        message: None,
        picture: None,
    };

    pub(crate) fn data(data: Value) -> Self {
        Self {
            data: Some(data),
            ..Self::EMPTY
        }
    }

    pub(crate) fn message(message: String) -> Self {
        Self {
            message: Some(message),
            ..Self::EMPTY
        }
    }

    /// An answer in words, with the same as data.
    pub(crate) fn told(message: String, data: Value) -> Self {
        Self {
            data: Some(data),
            message: Some(message),
            ..Self::EMPTY
        }
    }

    pub(crate) fn declined(error: String) -> Self {
        Self {
            success: false,
            error: Some(error),
            ..Self::EMPTY
        }
    }
}
