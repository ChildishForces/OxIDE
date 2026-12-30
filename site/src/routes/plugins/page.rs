use ossido::{Props, Request, handler};

#[Props]
struct PluginsProps {}

#[handler]
async fn get_server_side_props(_req: Request) -> PluginsProps {
    PluginsProps {}
}
