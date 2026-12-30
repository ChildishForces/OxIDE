use ossido::{Props, Request, handler};
use oxide_site_content::{DocGroup, docs};

#[Props]
struct DocsIndexProps {
    groups: Vec<DocGroup>,
}

#[handler]
async fn get_server_side_props(_req: Request) -> DocsIndexProps {
    DocsIndexProps {
        groups: docs().nav(),
    }
}
