use ossido::{Props, Request, handler};
use oxide_site_content::{Release, release};

#[Props]
struct DownloadProps {
    release: Release,
}

#[handler]
async fn get_server_side_props(_req: Request) -> DownloadProps {
    DownloadProps {
        release: release::current().clone(),
    }
}
