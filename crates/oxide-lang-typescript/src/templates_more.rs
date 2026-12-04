//! More New Project templates (S25, WebStorm's): an Express server, a
//! React, Vue or Svelte app on Vite, a library, a static web page. Files
//! only, as the others (D-376): the package manager installs on opening or
//! on the first run.

use oxide_workbench::language::ProjectTemplate;

use crate::templates::package_name;

fn template(
    group: &'static str,
    name: &'static str,
    description: &'static str,
    files: fn(&str) -> Vec<(String, String)>,
) -> ProjectTemplate {
    ProjectTemplate {
        group,
        name,
        description,
        files,
        details: None,
        actions: Vec::new(),
        fields: Vec::new(),
        generate: None,
    }
}

pub fn all() -> Vec<ProjectTemplate> {
    vec![
        template(
            "TypeScript",
            "Express Server",
            "A web server with Express 5 in src/server.ts: npm start serves on port 3000.",
            express,
        ),
        template(
            "TypeScript",
            "React App (Vite)",
            "React 19 with Vite: npm run dev for the development server, npm run build for the site.",
            react,
        ),
        template(
            "TypeScript",
            "Vue App (Vite)",
            "Vue 3 single-file components with Vite.",
            vue,
        ),
        template(
            "TypeScript",
            "Svelte App (Vite)",
            "Svelte 5 with Vite.",
            svelte,
        ),
        template(
            "TypeScript",
            "Next.js App",
            "Next.js 15 with the App Router: app/layout.tsx and app/page.tsx; npm run dev serves it.",
            next,
        ),
        template(
            "TypeScript",
            "Angular App",
            "Angular 20 with a standalone component: npm start serves it (ng serve).",
            angular,
        ),
        template(
            "TypeScript",
            "Library",
            "An npm package built by tsc into dist/, with its type declarations and node:test tests.",
            library,
        ),
        template(
            "JavaScript",
            "Static Web Page",
            "index.html with a style sheet and a script: no build, open it or serve it.",
            web_page,
        ),
    ]
}

fn json_package(name: &str, scripts: &str, deps: &str, dev: &str) -> String {
    format!(
        "{{\n  \"name\": \"{}\",\n  \"version\": \"0.1.0\",\n  \"private\": true,\n  \"type\": \"module\",\n  \"scripts\": {{\n{scripts}\n  }},\n  \"dependencies\": {{\n{deps}\n  }},\n  \"devDependencies\": {{\n{dev}\n  }}\n}}\n",
        package_name(name)
    )
}

const VITE_TSCONFIG: &str = r#"{
  "compilerOptions": {
    "target": "es2022",
    "module": "esnext",
    "moduleResolution": "bundler",
    "jsx": "react-jsx",
    "strict": true,
    "noEmit": true,
    "skipLibCheck": true,
    "isolatedModules": true,
    "types": ["vite/client"]
  },
  "include": ["src"]
}
"#;

fn index_html(title: &str, entry: &str) -> String {
    format!(
        "<!doctype html>\n<html lang=\"en\">\n  <head>\n    <meta charset=\"UTF-8\" />\n    <meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\" />\n    <title>{title}</title>\n  </head>\n  <body>\n    <div id=\"app\"></div>\n    <script type=\"module\" src=\"{entry}\"></script>\n  </body>\n</html>\n"
    )
}

fn express(name: &str) -> Vec<(String, String)> {
    vec![
        (
            "package.json".into(),
            json_package(
                name,
                "    \"start\": \"node src/server.ts\",\n    \"dev\": \"node --watch src/server.ts\",\n    \"test\": \"node --test\"",
                "    \"express\": \"^5.1.0\"",
                "    \"@types/express\": \"^5.0.0\",\n    \"@types/node\": \"^24.0.0\",\n    \"typescript\": \"^5.9.0\"",
            ),
        ),
        (
            "tsconfig.json".into(),
            "{\n  \"compilerOptions\": {\n    \"target\": \"es2024\",\n    \"module\": \"nodenext\",\n    \"moduleResolution\": \"nodenext\",\n    \"strict\": true,\n    \"erasableSyntaxOnly\": true,\n    \"verbatimModuleSyntax\": true,\n    \"noEmit\": true,\n    \"skipLibCheck\": true\n  },\n  \"include\": [\"src\"]\n}\n".into(),
        ),
        (
            "src/server.ts".into(),
            "import express, { type Request, type Response } from \"express\";\n\nconst app = express();\nconst port = Number(process.env.PORT ?? 3000);\n\napp.use(express.json());\n\napp.get(\"/\", (_req: Request, res: Response) => {\n  res.json({ message: \"Hello, world!\" });\n});\n\napp.listen(port, () => {\n  console.log(`Listening on http://localhost:${port}`);\n});\n".into(),
        ),
        (".gitignore".into(), "node_modules/\n".into()),
    ]
}

fn react(name: &str) -> Vec<(String, String)> {
    vec![
        (
            "package.json".into(),
            json_package(
                name,
                "    \"dev\": \"vite\",\n    \"build\": \"tsc && vite build\",\n    \"preview\": \"vite preview\"",
                "    \"react\": \"^19.1.0\",\n    \"react-dom\": \"^19.1.0\"",
                "    \"@types/react\": \"^19.1.0\",\n    \"@types/react-dom\": \"^19.1.0\",\n    \"@vitejs/plugin-react\": \"^5.0.0\",\n    \"typescript\": \"^5.9.0\",\n    \"vite\": \"^7.0.0\"",
            ),
        ),
        ("tsconfig.json".into(), VITE_TSCONFIG.into()),
        (
            "vite.config.ts".into(),
            "import { defineConfig } from \"vite\";\nimport react from \"@vitejs/plugin-react\";\n\nexport default defineConfig({\n  plugins: [react()],\n});\n".into(),
        ),
        ("index.html".into(), index_html(name, "/src/main.tsx")),
        (
            "src/main.tsx".into(),
            "import { StrictMode } from \"react\";\nimport { createRoot } from \"react-dom/client\";\nimport App from \"./App\";\n\ncreateRoot(document.getElementById(\"app\")!).render(\n  <StrictMode>\n    <App />\n  </StrictMode>,\n);\n".into(),
        ),
        (
            "src/App.tsx".into(),
            "import { useState } from \"react\";\n\nexport default function App() {\n  const [count, setCount] = useState(0);\n  return (\n    <main>\n      <h1>Hello, world!</h1>\n      <button onClick={() => setCount(count + 1)}>Clicked {count} times</button>\n    </main>\n  );\n}\n".into(),
        ),
        (".gitignore".into(), "node_modules/\ndist/\n".into()),
    ]
}

fn vue(name: &str) -> Vec<(String, String)> {
    vec![
        (
            "package.json".into(),
            json_package(
                name,
                "    \"dev\": \"vite\",\n    \"build\": \"vue-tsc --noEmit && vite build\",\n    \"preview\": \"vite preview\"",
                "    \"vue\": \"^3.5.0\"",
                "    \"@vitejs/plugin-vue\": \"^6.0.0\",\n    \"typescript\": \"^5.9.0\",\n    \"vite\": \"^7.0.0\",\n    \"vue-tsc\": \"^3.0.0\"",
            ),
        ),
        ("tsconfig.json".into(), VITE_TSCONFIG.replace("\"jsx\": \"react-jsx\",\n    ", "")),
        (
            "vite.config.ts".into(),
            "import { defineConfig } from \"vite\";\nimport vue from \"@vitejs/plugin-vue\";\n\nexport default defineConfig({\n  plugins: [vue()],\n});\n".into(),
        ),
        ("index.html".into(), index_html(name, "/src/main.ts")),
        (
            "src/main.ts".into(),
            "import { createApp } from \"vue\";\nimport App from \"./App.vue\";\n\ncreateApp(App).mount(\"#app\");\n".into(),
        ),
        (
            "src/App.vue".into(),
            "<script setup lang=\"ts\">\nimport { ref } from \"vue\";\n\nconst count = ref(0);\n</script>\n\n<template>\n  <main>\n    <h1>Hello, world!</h1>\n    <button @click=\"count++\">Clicked {{ count }} times</button>\n  </main>\n</template>\n".into(),
        ),
        (
            "src/env.d.ts".into(),
            "declare module \"*.vue\" {\n  import type { DefineComponent } from \"vue\";\n  const component: DefineComponent;\n  export default component;\n}\n".into(),
        ),
        (".gitignore".into(), "node_modules/\ndist/\n".into()),
    ]
}

fn svelte(name: &str) -> Vec<(String, String)> {
    vec![
        (
            "package.json".into(),
            json_package(
                name,
                "    \"dev\": \"vite\",\n    \"build\": \"vite build\",\n    \"preview\": \"vite preview\"",
                "",
                "    \"@sveltejs/vite-plugin-svelte\": \"^6.0.0\",\n    \"svelte\": \"^5.0.0\",\n    \"typescript\": \"^5.9.0\",\n    \"vite\": \"^7.0.0\"",
            ),
        ),
        ("tsconfig.json".into(), VITE_TSCONFIG.replace("\"jsx\": \"react-jsx\",\n    ", "")),
        (
            "vite.config.ts".into(),
            "import { defineConfig } from \"vite\";\nimport { svelte } from \"@sveltejs/vite-plugin-svelte\";\n\nexport default defineConfig({\n  plugins: [svelte()],\n});\n".into(),
        ),
        ("index.html".into(), index_html(name, "/src/main.ts")),
        (
            "src/main.ts".into(),
            "import { mount } from \"svelte\";\nimport App from \"./App.svelte\";\n\nmount(App, { target: document.getElementById(\"app\")! });\n".into(),
        ),
        (
            "src/App.svelte".into(),
            "<script lang=\"ts\">\n  let count = $state(0);\n</script>\n\n<main>\n  <h1>Hello, world!</h1>\n  <button onclick={() => count++}>Clicked {count} times</button>\n</main>\n".into(),
        ),
        (".gitignore".into(), "node_modules/\ndist/\n".into()),
    ]
}

fn next(name: &str) -> Vec<(String, String)> {
    vec![
        (
            "package.json".into(),
            json_package(
                name,
                "    \"dev\": \"next dev\",\n    \"build\": \"next build\",\n    \"start\": \"next start\"",
                "    \"next\": \"^15.4.0\",\n    \"react\": \"^19.1.0\",\n    \"react-dom\": \"^19.1.0\"",
                "    \"@types/node\": \"^24.0.0\",\n    \"@types/react\": \"^19.1.0\",\n    \"@types/react-dom\": \"^19.1.0\",\n    \"typescript\": \"^5.9.0\"",
            ),
        ),
        (
            "tsconfig.json".into(),
            "{\n  \"compilerOptions\": {\n    \"target\": \"es2022\",\n    \"lib\": [\"dom\", \"dom.iterable\", \"esnext\"],\n    \"module\": \"esnext\",\n    \"moduleResolution\": \"bundler\",\n    \"jsx\": \"preserve\",\n    \"strict\": true,\n    \"noEmit\": true,\n    \"incremental\": true,\n    \"isolatedModules\": true,\n    \"resolveJsonModule\": true,\n    \"skipLibCheck\": true,\n    \"plugins\": [{ \"name\": \"next\" }]\n  },\n  \"include\": [\"next-env.d.ts\", \"**/*.ts\", \"**/*.tsx\", \".next/types/**/*.ts\"],\n  \"exclude\": [\"node_modules\"]\n}\n".into(),
        ),
        (
            "next.config.ts".into(),
            "import type { NextConfig } from \"next\";\n\nconst config: NextConfig = {};\n\nexport default config;\n".into(),
        ),
        (
            "app/layout.tsx".into(),
            format!("export const metadata = {{ title: \"{name}\" }};\n\nexport default function RootLayout({{ children }}: {{ children: React.ReactNode }}) {{\n  return (\n    <html lang=\"en\">\n      <body>{{children}}</body>\n    </html>\n  );\n}}\n"),
        ),
        (
            "app/page.tsx".into(),
            "export default function Home() {\n  return (\n    <main>\n      <h1>Hello, world!</h1>\n    </main>\n  );\n}\n".into(),
        ),
        (".gitignore".into(), "node_modules/\n.next/\nnext-env.d.ts\n".into()),
    ]
}

fn angular(name: &str) -> Vec<(String, String)> {
    let pkg = package_name(name);
    vec![
        (
            "package.json".into(),
            json_package(
                name,
                "    \"start\": \"ng serve\",\n    \"build\": \"ng build\"",
                "    \"@angular/common\": \"^20.0.0\",\n    \"@angular/compiler\": \"^20.0.0\",\n    \"@angular/core\": \"^20.0.0\",\n    \"@angular/platform-browser\": \"^20.0.0\",\n    \"rxjs\": \"^7.8.0\",\n    \"tslib\": \"^2.8.0\"",
                "    \"@angular/build\": \"^20.0.0\",\n    \"@angular/cli\": \"^20.0.0\",\n    \"@angular/compiler-cli\": \"^20.0.0\",\n    \"typescript\": \"~5.8.0\"",
            ),
        ),
        (
            "angular.json".into(),
            format!("{{\n  \"$schema\": \"./node_modules/@angular/cli/lib/config/schema.json\",\n  \"version\": 1,\n  \"newProjectRoot\": \"projects\",\n  \"projects\": {{\n    \"{pkg}\": {{\n      \"projectType\": \"application\",\n      \"root\": \"\",\n      \"sourceRoot\": \"src\",\n      \"architect\": {{\n        \"build\": {{\n          \"builder\": \"@angular/build:application\",\n          \"options\": {{\n            \"browser\": \"src/main.ts\",\n            \"index\": \"src/index.html\",\n            \"tsConfig\": \"tsconfig.json\"\n          }}\n        }},\n        \"serve\": {{\n          \"builder\": \"@angular/build:dev-server\",\n          \"options\": {{ \"buildTarget\": \"{pkg}:build\" }}\n        }}\n      }}\n    }}\n  }}\n}}\n"),
        ),
        (
            "tsconfig.json".into(),
            "{\n  \"compilerOptions\": {\n    \"target\": \"es2022\",\n    \"module\": \"preserve\",\n    \"strict\": true,\n    \"experimentalDecorators\": true,\n    \"skipLibCheck\": true,\n    \"isolatedModules\": true\n  },\n  \"files\": [\"src/main.ts\"]\n}\n".into(),
        ),
        (
            "src/index.html".into(),
            format!("<!doctype html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"utf-8\">\n  <title>{name}</title>\n  <base href=\"/\">\n</head>\n<body>\n  <app-root></app-root>\n</body>\n</html>\n"),
        ),
        (
            "src/main.ts".into(),
            "import { bootstrapApplication } from \"@angular/platform-browser\";\nimport { App } from \"./app/app\";\n\nbootstrapApplication(App).catch((err) => console.error(err));\n".into(),
        ),
        (
            "src/app/app.ts".into(),
            "import { Component, signal } from \"@angular/core\";\n\n@Component({\n  selector: \"app-root\",\n  template: `\n    <h1>Hello, world!</h1>\n    <button (click)=\"count.set(count() + 1)\">Clicked {{ count() }} times</button>\n  `,\n})\nexport class App {\n  count = signal(0);\n}\n".into(),
        ),
        (".gitignore".into(), "node_modules/\ndist/\n.angular/\n".into()),
    ]
}

fn library(name: &str) -> Vec<(String, String)> {
    let pkg = package_name(name);
    vec![
        (
            "package.json".into(),
            format!(
                "{{\n  \"name\": \"{pkg}\",\n  \"version\": \"0.1.0\",\n  \"type\": \"module\",\n  \"main\": \"dist/index.js\",\n  \"types\": \"dist/index.d.ts\",\n  \"exports\": {{\n    \".\": {{\n      \"types\": \"./dist/index.d.ts\",\n      \"default\": \"./dist/index.js\"\n    }}\n  }},\n  \"files\": [\"dist\"],\n  \"scripts\": {{\n    \"build\": \"tsc -p .\",\n    \"test\": \"node --test\",\n    \"prepublishOnly\": \"npm run build\"\n  }},\n  \"devDependencies\": {{\n    \"@types/node\": \"^24.0.0\",\n    \"typescript\": \"^5.9.0\"\n  }}\n}}\n"
            ),
        ),
        (
            "tsconfig.json".into(),
            "{\n  \"compilerOptions\": {\n    \"target\": \"es2022\",\n    \"module\": \"nodenext\",\n    \"moduleResolution\": \"nodenext\",\n    \"strict\": true,\n    \"declaration\": true,\n    \"outDir\": \"dist\",\n    \"rootDir\": \"src\",\n    \"skipLibCheck\": true\n  },\n  \"include\": [\"src\"],\n  \"exclude\": [\"src/**/*.test.ts\"]\n}\n".into(),
        ),
        (
            "src/index.ts".into(),
            "/** Adds two numbers. */\nexport function add(a: number, b: number): number {\n  return a + b;\n}\n".into(),
        ),
        (
            "src/index.test.ts".into(),
            "import { test } from \"node:test\";\nimport assert from \"node:assert/strict\";\nimport { add } from \"./index.ts\";\n\ntest(\"adds\", () => {\n  assert.equal(add(1, 2), 3);\n});\n".into(),
        ),
        (".gitignore".into(), "node_modules/\ndist/\n".into()),
    ]
}

fn web_page(name: &str) -> Vec<(String, String)> {
    vec![
        (
            "index.html".into(),
            format!(
                "<!doctype html>\n<html lang=\"en\">\n<head>\n  <meta charset=\"UTF-8\">\n  <meta name=\"viewport\" content=\"width=device-width, initial-scale=1.0\">\n  <title>{name}</title>\n  <link rel=\"stylesheet\" href=\"style.css\">\n</head>\n<body>\n  <h1>Hello, world!</h1>\n  <script src=\"script.js\"></script>\n</body>\n</html>\n"
            ),
        ),
        (
            "style.css".into(),
            "body {\n  font-family: system-ui, sans-serif;\n  margin: 2rem;\n}\n".into(),
        ),
        (
            "script.js".into(),
            "document.querySelector(\"h1\").addEventListener(\"click\", (e) => {\n  e.target.textContent = \"Hello again!\";\n});\n".into(),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_are_whole() {
        for t in all() {
            let files = (t.files)("My App");
            assert!(!files.is_empty(), "{}", t.name);
            for (path, text) in files {
                if path.ends_with(".json") {
                    serde_json::from_str::<serde_json::Value>(&text)
                        .unwrap_or_else(|e| panic!("{}: {path}: {e}\n{text}", t.name));
                }
            }
        }
    }
}
