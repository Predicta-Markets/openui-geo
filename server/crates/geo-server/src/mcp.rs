//! `/mcp`: the geo tools, the map prompt and the dataset briefs over MCP (Streamable HTTP).
//!
//! Every answer comes from the code the HTTP surface uses: tools run through `llm::run_tool`, the
//! tool list is `geo_llm::tools::render(Format::Mcp)`, the prompt is `geo_llm::prompt::fragment`,
//! and briefs go through `datasets::readable`. The server is stateless: each POST carries its own
//! bearer token, and the host is the `auth::Host` the token middleware put on that request. The
//! `Host` header is never used for identity.

use std::sync::Arc;

use axum::http::request::Parts;
use geo_llm::prompt::fragment;
use geo_llm::tools::{Format, render};
use geo_registry::brief;
use rmcp::ErrorData;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Extensions,
    GetPromptRequestParams, GetPromptResponse, GetPromptResult, Implementation, InitializeResult,
    ListPromptsResult, ListResourcesResult, ListToolsResult, PaginatedRequestParams, Prompt,
    PromptArgument, PromptMessage, ReadResourceRequestParams, ReadResourceResponse,
    ReadResourceResult, Resource, ResourceContents, Role, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{RoleServer, ServerHandler};
use serde_json::{Value, json};

use crate::app::AppState;
use crate::auth::Host;
use crate::access::{internal, readable};
use crate::datasets::ShortBrief;
use crate::error::{ApiError, ErrorBody, ErrorEnvelope};
use crate::llm::run_tool;

/// Most bytes one `/mcp` POST may carry. rmcp caps bodies itself (at 4 MiB by default); this is
/// lower, since a tool call is a short JSON object.
pub const MCP_BODY_MAX_BYTES: usize = 1024 * 1024;

const PROMPT_NAME: &str = "geo_map_prompt";
const RESOURCE_PREFIX: &str = "geo://datasets/";
const RESOURCE_SUFFIX: &str = "/brief";

/// JSON-RPC error codes. Each one stands for an HTTP status: 401, 404 and 403, and 500 for the rest.
const UNAUTHORIZED: i32 = -32001;
const RESOURCE_NOT_FOUND: i32 = -32002;
const FORBIDDEN: i32 = -32003;
const INTERNAL: i32 = -32603;

/// The `/mcp` service, stateless, with the Host allow-list set from `GEO_PUBLIC_URL` when it is set.
pub fn service(state: AppState) -> StreamableHttpService<GeoMcp, LocalSessionManager> {
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_max_request_body_bytes(MCP_BODY_MAX_BYTES);
    // Without GEO_PUBLIC_URL the rmcp default stays: loopback hosts only.
    let config = match state
        .config
        .public_url
        .as_deref()
        .and_then(public_authority)
    {
        Some(authority) => config.with_allowed_hosts(
            ["localhost", "127.0.0.1", "::1", authority.as_str()].map(String::from),
        ),
        None => config,
    };
    StreamableHttpService::new(
        move || {
            Ok(GeoMcp {
                state: state.clone(),
            })
        },
        Arc::new(LocalSessionManager::default()),
        config,
    )
}

/// `host[:port]` of a base URL such as `https://geo.example.com:8443/base`.
fn public_authority(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("://")?;
    let authority = rest.split('/').next()?;
    (!authority.is_empty()).then(|| authority.to_string())
}

#[derive(Clone)]
pub struct GeoMcp {
    state: AppState,
}

/// The host the token middleware put on the request. Fails closed: no host means no answer.
pub(crate) fn host_from(extensions: &Extensions) -> Result<String, ErrorData> {
    extensions
        .get::<Parts>()
        .and_then(|parts| parts.extensions.get::<Host>())
        .map(|host| host.0.clone())
        .ok_or_else(|| {
            let e = ApiError::unauthorized();
            ErrorData::new(
                rmcp::model::ErrorCode(UNAUTHORIZED),
                e.message,
                Some(json!({"code": e.code})),
            )
        })
}

fn host_of(ctx: &RequestContext<RoleServer>) -> Result<String, ErrorData> {
    host_from(&ctx.extensions)
}

/// A JSON-RPC error for an ApiError: the status picks the code, the message is the HTTP one.
fn rpc(e: ApiError) -> ErrorData {
    let code = match e.status.as_u16() {
        404 => RESOURCE_NOT_FOUND,
        403 => FORBIDDEN,
        _ => INTERNAL,
    };
    ErrorData::new(
        rmcp::model::ErrorCode(code),
        e.message,
        Some(json!({"code": e.code})),
    )
}

/// The HTTP error envelope as text, the same body HTTP sends.
fn envelope(e: &ApiError) -> String {
    serde_json::to_string(&ErrorEnvelope {
        error: ErrorBody {
            code: e.code.to_string(),
            message: e.message.clone(),
            detail: e.detail.clone(),
        },
    })
    .unwrap_or_default()
}

/// The URI of a dataset's brief resource.
fn brief_uri(id: &str) -> String {
    format!("{RESOURCE_PREFIX}{id}{RESOURCE_SUFFIX}")
}

/// The dataset id in a brief URI, or None for any other URI.
fn dataset_id(uri: &str) -> Option<&str> {
    let id = uri
        .strip_prefix(RESOURCE_PREFIX)?
        .strip_suffix(RESOURCE_SUFFIX)?;
    (!id.is_empty() && !id.contains('/')).then_some(id)
}

/// One tool from `render(Format::Mcp)`: name, description and input schema only.
fn tool(v: &Value) -> Option<Tool> {
    let name = v.get("name")?.as_str()?;
    let description = v.get("description")?.as_str()?;
    let schema = v.get("inputSchema")?.as_object()?;
    Some(Tool::new(
        name.to_string(),
        description.to_string(),
        Arc::new(schema.clone()),
    ))
}

impl ServerHandler for GeoMcp {
    fn get_info(&self) -> ServerConfig {
        InitializeResult::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_prompts()
                .enable_resources()
                .build(),
        )
        .with_server_info(Implementation::new("geo-server", env!("CARGO_PKG_VERSION")))
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        host_of(&ctx)?;
        let tools: Vec<Tool> = match render(Format::Mcp) {
            Value::Array(items) => items.iter().filter_map(tool).collect(),
            _ => Vec::new(),
        };
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        ctx: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let host = host_of(&ctx)?;
        let body = match &request.arguments {
            Some(args) => serde_json::to_vec(args)
                .map_err(|_| ErrorData::internal_error("Bad arguments.", None))?,
            None => Vec::new(),
        };
        let result = match run_tool(&self.state, &host, &request.name, &body).await {
            Ok(value) => CallToolResult::success(vec![ContentBlock::text(value.to_string())]),
            Err(e) => CallToolResult::error(vec![ContentBlock::text(envelope(&e))]),
        };
        Ok(result.into())
    }

    async fn list_prompts(
        &self,
        _request: Option<PaginatedRequestParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<ListPromptsResult, ErrorData> {
        host_of(&ctx)?;
        let components = PromptArgument::new("components")
            .with_description(
                "Comma-separated component names, for example GeoMap,VectorLayer,MapLegend.",
            )
            .with_required(true);
        let prompt = Prompt::new(
            PROMPT_NAME,
            Some("The prompt fragment for the named map components."),
            Some(vec![components]),
        );
        Ok(ListPromptsResult::with_all_items(vec![prompt]))
    }

    async fn get_prompt(
        &self,
        request: GetPromptRequestParams,
        ctx: RequestContext<RoleServer>,
    ) -> Result<GetPromptResponse, ErrorData> {
        host_of(&ctx)?;
        if request.name != PROMPT_NAME {
            return Err(ErrorData::invalid_params(
                format!("No such prompt: {}.", request.name),
                None,
            ));
        }
        let names: Vec<String> = request
            .arguments
            .as_ref()
            .and_then(|args| args.get("components"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .split(',')
            .map(str::to_string)
            .collect();
        let text = fragment(&names).map_err(|e| ErrorData::invalid_params(e.to_string(), None))?;
        Ok(GetPromptResult::new(vec![PromptMessage::new_text(Role::User, text)]).into())
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        ctx: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        let host = host_of(&ctx)?;
        let datasets = geo_registry::list(&self.state.pool, &host, None, None)
            .await
            .map_err(|e| rpc(internal(e)))?;
        let resources = datasets
            .iter()
            .map(|d| {
                Resource::new(brief_uri(&d.id), format!("{} brief", d.id))
                    .with_mime_type("application/json")
            })
            .collect();
        Ok(ListResourcesResult::with_all_items(resources))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        ctx: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        let host = host_of(&ctx)?;
        let id = dataset_id(&request.uri).ok_or_else(|| {
            ErrorData::new(
                rmcp::model::ErrorCode(RESOURCE_NOT_FOUND),
                "No such resource.",
                None,
            )
        })?;
        // The same check and the same short body as GET /v1/datasets/{id}/brief.
        let dataset = readable(&self.state, id, &host).await.map_err(rpc)?;
        let body = ShortBrief {
            id: dataset.id.clone(),
            brief: brief::short(&dataset),
        };
        let text = serde_json::to_string(&body).map_err(|_| rpc(ApiError::internal()))?;
        Ok(
            ReadResourceResult::new(vec![ResourceContents::TextResourceContents {
                uri: request.uri,
                mime_type: Some("application/json".into()),
                text,
                meta: None,
            }])
            .into(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_host_on_the_request_is_unauthorized() {
        let (parts, ()) = axum::http::Request::builder()
            .body(())
            .unwrap()
            .into_parts();
        let mut ext = Extensions::default();
        ext.insert(parts);
        let err = host_from(&ext).unwrap_err();
        assert_eq!(err.code.0, UNAUTHORIZED);
        assert_eq!(err.message, ApiError::unauthorized().message);
        assert_eq!(err.data.unwrap()["code"], "unauthorized");
    }

    #[test]
    fn no_request_parts_at_all_is_unauthorized() {
        let err = host_from(&Extensions::default()).unwrap_err();
        assert_eq!(err.code.0, UNAUTHORIZED);
    }

    #[test]
    fn the_token_host_is_the_identity() {
        let (mut parts, ()) = axum::http::Request::builder()
            .header("host", "evil.example")
            .body(())
            .unwrap()
            .into_parts();
        parts.extensions.insert(Host("levdex".into()));
        let mut ext = Extensions::default();
        ext.insert(parts);
        assert_eq!(host_from(&ext).unwrap(), "levdex");
    }

    #[test]
    fn brief_uris_round_trip() {
        assert_eq!(brief_uri("ds_wards"), "geo://datasets/ds_wards/brief");
        assert_eq!(
            dataset_id("geo://datasets/ds_wards/brief"),
            Some("ds_wards")
        );
        assert_eq!(dataset_id("geo://datasets//brief"), None);
        assert_eq!(dataset_id("geo://datasets/a/b/brief"), None);
        assert_eq!(dataset_id("https://example.com/ds_wards/brief"), None);
    }

    #[test]
    fn public_url_gives_its_authority() {
        assert_eq!(
            public_authority("https://geo.example.com:8443/base").as_deref(),
            Some("geo.example.com:8443")
        );
        assert_eq!(
            public_authority("http://localhost:8080").as_deref(),
            Some("localhost:8080")
        );
    }
}
