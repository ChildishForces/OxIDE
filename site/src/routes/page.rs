use ossido::{Props, Request, handler};
use oxide_site_content::{DocLink, Release, docs, release};

#[Props]
struct HomeProps {
    release: Release,
    /// Pages of the documentation the home page shows as highlights.
    highlights: Vec<DocLink>,
    /// The languages' pages.
    languages: Vec<DocLink>,
}

#[handler]
async fn get_server_side_props(_req: Request) -> HomeProps {
    HomeProps {
        release: release::current().clone(),
        highlights: docs().highlights(),
        languages: docs().languages(),
    }
}
