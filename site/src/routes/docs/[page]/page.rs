use ossido::axum::http::{HeaderMap, StatusCode};
use ossido::{Props, Request, Response, StaticPaths, Type, handler, static_paths};
use oxide_site_content::{DocGroup, DocHeading, DocLink, docs};

/// A page of the documentation.
#[Type]
struct DocPageProps {
    id: String,
    title: String,
    group: String,
    summary: String,
    /// Its Markdown, rendered.
    html: String,
    /// Its `##` and `###` headings.
    toc: Vec<DocHeading>,
    /// The day it last changed, `YYYY-MM-DD`.
    modified: String,
    /// Every page, for the sidebar.
    nav: Vec<DocGroup>,
    previous: Option<DocLink>,
    next: Option<DocLink>,
}

#[handler]
async fn get_server_side_props(req: Request) -> Response {
    let id = req.params.get("page").cloned().unwrap_or_default();
    let d = docs();
    let Some(page) = d.get(&id) else {
        return Response::Custom((StatusCode::NOT_FOUND, HeaderMap::new(), "Not found".into()));
    };
    let (previous, next) = d.neighbours(&id);
    let link = |p: &oxide_site_content::Page| DocLink {
        id: p.id.clone(),
        title: p.title.clone(),
        summary: p.summary.clone(),
    };
    Response::Props(Props::new(DocPageProps {
        id: page.id.clone(),
        title: page.title.clone(),
        group: page.group.clone(),
        summary: page.summary.clone(),
        html: page.html.clone(),
        toc: page.toc.clone(),
        modified: page.modified.clone(),
        nav: d.nav(),
        previous: previous.map(link),
        next: next.map(link),
    }))
}

/// Every page, for the static build.
#[static_paths]
async fn static_paths(paths: &mut StaticPaths) {
    for page in &docs().pages {
        paths.register(|params| {
            params.param("page", page.id.as_str());
        });
    }
}
