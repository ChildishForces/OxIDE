//! Writes the site's search index (every section of every page) to standard
//! output, as JSON: `public/search-index.json`, made by `npm run content`.

fn main() {
    let index = oxide_site_content::docs().search_index();
    print!("{}", serde_json::to_string(&index).expect("serializable"));
}
