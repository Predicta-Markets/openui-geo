use utoipa::openapi::security::{HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::{Modify, OpenApi};

struct BearerAuth;

impl Modify for BearerAuth {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "bearer",
            SecurityScheme::Http(HttpBuilder::new().scheme(HttpAuthScheme::Bearer).build()),
        );
    }
}

#[derive(OpenApi)]
#[openapi(
    info(title = "geo-server", description = "openui-geo server: one base URL for datasets, queries, tiles and briefs."),
    paths(
        crate::app::health,
        crate::app::version,
        crate::app::openapi_json,
        crate::app::docs,
        crate::datasets::list,
        crate::datasets::get_one,
        crate::datasets::delete_one,
        crate::datasets::pin,
        crate::datasets::brief,
        crate::projections::register,
        crate::datasets::create,
        crate::jobs::get_one,
        crate::tiles::tilejson,
        crate::tiles::tile,
        crate::raster::stats,
        crate::query::query,
        crate::reaggregate::reaggregate,
        crate::llm::prompt,
        crate::llm::tools,
        crate::llm::call_tool,
        crate::boundaries::register,
        crate::boundaries::list,
        crate::boundaries::rollup,
        crate::crosswalks::register,
        crate::geographies::spatial_join,
        crate::geographies::create,
        crate::geographies::get_one,
        crate::geographies::patch,
        crate::geographies::codes,
    ),
    components(schemas(
        crate::error::ErrorEnvelope,
        crate::error::ErrorBody,
        crate::app::HealthResponse,
        crate::app::VersionResponse,
        crate::projections::RegisterResponse,
        crate::datasets::Created,
        crate::datasets::JobAccepted,
        crate::datasets::UrlRegistration,
        crate::jobs::JobView,
        crate::query::QueryRequest,
        crate::query::JsonResult,
        crate::query::Materialized,
        crate::boundaries::BoundaryLines,
        crate::boundaries::BoundaryLine,
        crate::boundaries::RollupRequest,
        crate::boundaries::RollupResponse,
        crate::crosswalks::CrosswalkResponse,
        crate::reaggregate::ReaggregateRequest,
        crate::reaggregate::ReaggregateResponse,
        crate::geographies::SpatialJoinRequest,
        crate::geographies::AggregateRequest,
        crate::geographies::SpatialJoinResponse,
        crate::geographies::JoinSummary,
        crate::geographies::MatchRequest,
        crate::geographies::ActionBody,
        crate::geographies::MatchView,
        crate::geographies::RowView,
        crate::geographies::CandidateView,
        crate::geographies::CodeList,
        crate::geographies::CodeItem,
    )),
    modifiers(&BearerAuth)
)]
pub struct ApiDoc;
