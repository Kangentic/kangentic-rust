//! `src/shared/error-reporting/sentry-data-collection.ts`: what the Sentry SDK may collect on its own, which
//! is nothing.

use serde::Serialize;

/// The SDK's `dataCollection` option.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[expect(
    clippy::struct_excessive_bools,
    reason = "one switch for each option of the SDK"
)]
pub struct DataCollection {
    pub user_info: bool,
    pub cookies: bool,
    pub http_headers: RequestAndResponse,
    /// The kinds of body to collect.
    pub http_bodies: [&'static str; 0],
    pub url_query_params: bool,
    #[serde(rename = "graphQL")]
    pub graph_ql: DocumentAndVariables,
    #[serde(rename = "genAI")]
    pub gen_ai: InputsAndOutputs,
    pub mcp: InputsAndOutputs,
    pub database_query_data: bool,
    pub queues: bool,
    pub stack_frame_variables: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct RequestAndResponse {
    pub request: bool,
    pub response: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct DocumentAndVariables {
    pub document: bool,
    pub variables: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct InputsAndOutputs {
    pub inputs: bool,
    pub outputs: bool,
}

pub const SENTRY_DATA_COLLECTION: DataCollection = DataCollection {
    user_info: false,
    cookies: false,
    http_headers: RequestAndResponse {
        request: false,
        response: false,
    },
    http_bodies: [],
    url_query_params: false,
    graph_ql: DocumentAndVariables {
        document: false,
        variables: false,
    },
    gen_ai: InputsAndOutputs {
        inputs: false,
        outputs: false,
    },
    mcp: InputsAndOutputs {
        inputs: false,
        outputs: false,
    },
    database_query_data: false,
    queues: false,
    stack_frame_variables: false,
};

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn collects_nothing() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "sentry-data-collection") {
            case.assert_returns(&SENTRY_DATA_COLLECTION);
        }
    }
}
