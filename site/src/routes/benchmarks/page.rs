use ossido::{Props, Request, handler};

#[Props]
struct BenchmarksProps {}

#[handler]
async fn get_server_side_props(_req: Request) -> BenchmarksProps {
    BenchmarksProps {}
}
