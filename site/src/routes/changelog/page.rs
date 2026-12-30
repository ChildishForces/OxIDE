use ossido::{Props, Request, handler};

#[Props]
struct ChangelogProps {}

#[handler]
async fn get_server_side_props(_req: Request) -> ChangelogProps {
    ChangelogProps {}
}
