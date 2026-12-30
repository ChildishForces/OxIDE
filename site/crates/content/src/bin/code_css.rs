//! Writes the code's colours (each class OxIDE's export uses, in the light
//! and the dark theme) to standard output: `src/styles/code.css`, made by
//! `npm run content`.

fn main() {
    print!("{}", oxide_site_content::docs().code_css());
}
