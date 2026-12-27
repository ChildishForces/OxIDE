#!/usr/bin/env python3
"""Takes the documentation's screenshots (D-1045).

Each shot in shots.toml is OxIDE run headless (`--snapshot`) on a prepared
project, driven by `OXIDE_SNAPSHOT_INPUT`, once in the light theme and once in
the dark, each with a data folder of its own (so nothing of yours shows and
nothing of yours is touched). The picture is cropped to the part the page is
about, the window's traffic lights drawn on where the crop shows them, and
saved beside the page's source:

    <crate>/<images>/<name>.light.png   <crate>/<images>/<name>.dark.png

A shot with `video = SECONDS` is also recorded (D-1064): its window's last
SECONDS of frames (OXIDE_SNAPSHOT_FRAMES), cropped the same way and encoded
with ffmpeg as <name>.light.mp4 and <name>.dark.mp4 beside its pictures. The
picture stays: it's the video's poster, and what the Documentation window
shows (it plays no video); the website plays the video.

Then each crate's shots.rs (the list its pages take theirs from) is written
again from the pictures that are there.

    python3 tools/docs-screenshots/shoot.py                # every shot
    python3 tools/docs-screenshots/shoot.py commit-window  # some of them
    python3 tools/docs-screenshots/shoot.py --raw DIR ...  # uncropped frames to DIR, to find crops
    python3 tools/docs-screenshots/shoot.py --list

It runs the release build (`cargo build --release -p oxide-app` first).
"""

import argparse
import json
import re
import os
import shutil
import subprocess
import sys
import tempfile
import tomllib
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parent.parent
SCALE = 2
THEMES = {"light": "Light", "dark": "Dark"}

# Fixed so the history and dates in the pictures never change.
GIT_ENV = {
    "GIT_AUTHOR_NAME": "Sam Rivera",
    "GIT_AUTHOR_EMAIL": "sam@example.com",
    "GIT_COMMITTER_NAME": "Sam Rivera",
    "GIT_COMMITTER_EMAIL": "sam@example.com",
    "GIT_CONFIG_GLOBAL": "/dev/null",
    "GIT_CONFIG_SYSTEM": "/dev/null",
}


def git(cwd, *args, date=None):
    env = dict(os.environ, **GIT_ENV)
    if date:
        env["GIT_AUTHOR_DATE"] = env["GIT_COMMITTER_DATE"] = date
    subprocess.run(["git", *args], cwd=cwd, env=env, check=True, stdout=subprocess.DEVNULL)


def edit(path, old, new):
    text = path.read_text()
    if old not in text:
        sys.exit(f"shoot: {path}: anchor not found: {old!r}")
    path.write_text(text.replace(old, new, 1))


def prepare_todo_service(dest):
    """The axum-service fixture as a project with a history: a few commits,
    a branch, and work in progress (two changed files and a new one)."""
    src = REPO / "fixtures" / "axum-service"
    shutil.copytree(src, dest, ignore=shutil.ignore_patterns("target"))
    readme = dest / "README.md"
    full_readme = readme.read_text()
    todos = dest / "src" / "routes" / "todos.rs"
    full_todos = todos.read_text()
    (dest / ".gitignore").write_text("/target\n")
    git(dest, "init", "-q", "-b", "main")
    # 1: the service without its README's last part.
    readme.write_text(full_readme.split("\n## ")[0] + "\n")
    git(dest, "add", "-A")
    git(dest, "commit", "-q", "-m", "Todo service: list, create, update and delete", date="2026-10-28T10:12:00+01:00")
    # 2: the README in full.
    readme.write_text(full_readme)
    git(dest, "commit", "-q", "-am", "Document running and measuring the service", date="2026-11-03T16:40:00+01:00")
    # 3: a branch with work of its own.
    git(dest, "branch", "feature/pagination")
    git(dest, "commit", "-q", "--allow-empty", "-m", "Tidy the router's routes", date="2026-11-12T09:05:00+01:00")
    # Work in progress: changed files and a new one, for Commit and the gutter.
    edit(todos, "pub fn router()", "/// The todo routes, mounted at `/todos`.\npub fn router()")
    models = dest / "src" / "models.rs"
    edit(models, "pub struct", "/// A todo as the API returns it.\npub struct")
    (dest / "src" / "routes" / "health.rs").write_text(
        "use axum::http::StatusCode;\n\n/// Whether the service is up.\npub async fn health() -> StatusCode {\n    StatusCode::OK\n}\n"
    )
    assert full_todos != todos.read_text()


def prepare_shaders(dest):
    """The viewers fixture's shaders, as a project of their own."""
    shutil.copytree(REPO / "fixtures" / "viewers" / "shaders", dest)


def prepare_greeter(dest):
    """The Swift package fixture (its GreetingCard has #Previews)."""
    shutil.copytree(REPO / "fixtures" / "swift-package", dest, ignore=shutil.ignore_patterns(".build", ".swiftpm"))


def prepare_notes(dest):
    """The Xcode fixture (a Mac and iOS app; its ContentView has a
    #Preview), without what a build or your machine left in it."""
    shutil.copytree(
        REPO / "fixtures" / "xcode-app", dest,
        ignore=shutil.ignore_patterns(".build", ".swiftpm", "DerivedData", "xcuserdata", "buildServer.json"),
    )
    # Its build server as committed (OxIDE's), so it doesn't ask to set
    # one up.
    (dest / "buildServer.json").write_text(subprocess.run(
        ["git", "-C", str(REPO), "show", "HEAD:fixtures/xcode-app/buildServer.json"],
        capture_output=True, text=True, check=True).stdout)


def prepare_previews(dest):
    """Files that open as previews and tables: the viewers fixture's images,
    a small CSV, a Markdown note and a PlantUML diagram."""
    shutil.copytree(REPO / "fixtures" / "viewers" / "images", dest / "images")
    (dest / "releases.csv").write_text(
        "version,date,channel,platforms,size_mb\n"
        "0.1.0,2026-12-04,alpha,macOS (Apple Silicon),66\n"
        "0.1.1,2026-12-18,alpha,macOS (Apple Silicon),66\n"
        "0.2.0,2027-01-22,beta,macOS (Apple Silicon and Intel),71\n"
        "0.3.0,2027-03-05,beta,macOS and Linux,74\n"
        "1.0.0,2027-05-14,stable,\"macOS, Linux and Windows\",79\n"
    )
    (dest / "requests.puml").write_text(
        "@startuml\n"
        "actor User\n"
        "participant \"todo-service\" as S\n"
        "database Store\n"
        "User -> S: POST /todos\n"
        "activate S\n"
        "S -> Store: create(todo)\n"
        "Store --> S: Todo\n"
        "S --> User: 201 Created\n"
        "deactivate S\n"
        "User -> S: GET /todos?done=false\n"
        "S -> Store: list(filter)\n"
        "Store --> S: [Todo]\n"
        "S --> User: 200 OK\n"
        "@enduml\n"
    )
    (dest / "notes.md").write_text(
        "# Release notes\n\n"
        "Notes for the **0.2** release, kept beside the code.\n\n"
        "## To do\n\n"
        "- [x] Pagination for `GET /todos`\n"
        "- [x] Filter by status\n"
        "- [ ] Rate limiting\n\n"
        "## Timings\n\n"
        "| Route         |    p50 |    p99 |\n"
        "|---------------|-------:|-------:|\n"
        "| `GET /todos`  | 1.2 ms | 4.8 ms |\n"
        "| `POST /todos` | 1.9 ms | 6.1 ms |\n\n"
        "## Trying it\n\n"
        "```sh\n"
        "curl -s localhost:3000/todos | jq\n"
        "```\n\n"
        "> Measured on an M3 Pro, release build.\n"
    )


def prepare_web(dest):
    """A small website: a page, its style sheets and its settings files, for
    the web languages' pages."""
    (dest / "css").mkdir(parents=True)
    (dest / "index.html").write_text(
        "<!doctype html>\n"
        "<html lang=\"en\">\n"
        "<head>\n"
        "  <meta charset=\"utf-8\">\n"
        "  <title>Todo</title>\n"
        "  <link rel=\"stylesheet\" href=\"css/styles.css\">\n"
        "</head>\n"
        "<body>\n"
        "  <header class=\"site-header\">\n"
        "    <h1>Todo</h1>\n"
        "  </header>\n"
        "  <main>\n"
        "    <ul class=\"todos\">\n"
        "      <li class=\"todo done\">Write the docs</li>\n"
        "      <li class=\"todo\">Ship the beta</li>\n"
        "    </ul>\n"
        "  </main>\n"
        "</body>\n"
        "</html>\n"
    )
    (dest / "css" / "styles.css").write_text(
        ":root {\n"
        "  --accent: #3574f0;\n"
        "}\n\n"
        ".site-header {\n"
        "  display: flex;\n"
        "  align-items: center;\n"
        "  padding: 12px 24px;\n"
        "  background: #1e1f22;\n"
        "}\n\n"
        ".todos {\n"
        "  list-style: none;\n"
        "  margin: 0;\n"
        "  padding: 0;\n"
        "}\n\n"
        ".todo {\n"
        "  padding: 8px 0;\n"
        "  border-bottom: 1px solid #393b40;\n"
        "  \n"
        "}\n\n"
        ".todo.done {\n"
        "  color: #868a91;\n"
        "  text-decoration: line-through;\n"
        "}\n"
    )
    (dest / "src").mkdir()
    (dest / "src" / "todos.ts").write_text(
        "export interface Todo {\n"
        "  id: number;\n"
        "  title: string;\n"
        "  done: boolean;\n"
        "}\n\n"
        "export function openTodos(todos: Todo[]): Todo[] {\n"
        "  return todos.filter((todo) => !todo.done);\n"
        "}\n\n"
        "const todos: Todo[] = [{ id: 1, title: \"Write the docs\", done: false }];\n"
        "\n"
    )
    (dest / "tsconfig.json").write_text(
        "{\n"
        "  \"compilerOptions\": {\n"
        "    \"target\": \"ES2022\",\n"
        "    \"module\": \"ESNext\",\n"
        "    \"strict\": true\n"
        "  },\n"
        "  \"include\": [\"src\"]\n"
        "}\n"
    )
    (dest / "requests.http").write_text(
        "### List the open todos\n"
        "GET http://localhost:3000/todos?done=false\n"
        "Accept: application/json\n\n"
        "### Add one\n"
        "POST http://localhost:3000/todos\n"
        "Content-Type: application/json\n\n"
        "{\"title\": \"Ship the beta\"}\n\n"
        "### Mark it done\n"
        "PATCH http://localhost:3000/todos/1\n"
        "\n"
    )
    (dest / "package.json").write_text(
        "{\n"
        "  \"name\": \"todo-web\",\n"
        "  \"version\": \"0.2.0\",\n"
        "  \"private\": true,\n"
        "  \"scripts\": {\n"
        "    \"dev\": \"vite\",\n"
        "    \"build\": \"vite build\"\n"
        "  },\n"
        "  \"devDependencies\": {\n"
        "    \"vite\": \"^6.0.0\"\n"
        "  }\n"
        "}\n"
    )


def prepare_shop(dest):
    """An XML document and its XSD schema, for XML's page."""
    dest.mkdir(parents=True)
    (dest / "shop.xsd").write_text(
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        '<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema">\n'
        '  <xs:element name="shop">\n'
        '    <xs:complexType>\n'
        '      <xs:sequence>\n'
        '        <xs:element name="item" maxOccurs="unbounded">\n'
        '          <xs:complexType>\n'
        '            <xs:sequence>\n'
        '              <xs:element name="name" type="xs:string">\n'
        '                <xs:annotation><xs:documentation>What the item is called on the shelf.</xs:documentation></xs:annotation>\n'
        '              </xs:element>\n'
        '              <xs:element name="price" type="xs:decimal">\n'
        '                <xs:annotation><xs:documentation>Its price, in the shop\'s currency.</xs:documentation></xs:annotation>\n'
        '              </xs:element>\n'
        '              <xs:element name="stock" type="xs:nonNegativeInteger" minOccurs="0"/>\n'
        '              <xs:element name="description" type="xs:string" minOccurs="0"/>\n'
        '            </xs:sequence>\n'
        '            <xs:attribute name="id" type="xs:string" use="required"/>\n'
        '            <xs:attribute name="size">\n'
        '              <xs:simpleType>\n'
        '                <xs:restriction base="xs:string">\n'
        '                  <xs:enumeration value="small"/><xs:enumeration value="medium"/><xs:enumeration value="large"/>\n'
        '                </xs:restriction>\n'
        '              </xs:simpleType>\n'
        '            </xs:attribute>\n'
        '          </xs:complexType>\n'
        '        </xs:element>\n'
        '      </xs:sequence>\n'
        '    </xs:complexType>\n'
        '  </xs:element>\n'
        '</xs:schema>\n'
    )
    (dest / "shop.xml").write_text(
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        '<shop xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"\n'
        '      xsi:noNamespaceSchemaLocation="shop.xsd">\n'
        '  <item id="mug" size="medium">\n'
        '    <name>Mug</name>\n'
        '    <price>12.50</price>\n'
        '    <stock>40</stock>\n'
        '  </item>\n'
        '  <item id="tee" size="large">\n'
        '    <name>T-shirt</name>\n'
        '    \n'
        '  </item>\n'
        '</shop>\n'
    )


def prepare_ci(dest):
    """A project with CI files: a GitHub Actions workflow, a GitLab CI/CD
    file and a Docker Compose file, for the YAML and CI pages."""
    (dest / ".github" / "workflows").mkdir(parents=True)
    (dest / ".github" / "workflows" / "ci.yml").write_text(
        "name: CI\n"
        "on:\n"
        "  push:\n"
        "    branches: [main]\n"
        "  pull_request:\n\n"
        "jobs:\n"
        "  test:\n"
        "    runs-on: ubuntu-latest\n"
        "    steps:\n"
        "      - uses: actions/checkout@v4\n"
        "      - id: version\n"
        "        run: echo \"value=$(cat VERSION)\" >> \"$GITHUB_OUTPUT\"\n"
        "      - run: cargo test --all-features\n\n"
        "  release:\n"
        "    needs: test\n"
        "    runs-on: ubuntu-latest\n"
        "    if: github.ref == 'refs/heads/main'\n"
        "    steps:\n"
        "      - run: echo \"Releasing\"\n"
    )
    (dest / ".gitlab-ci.yml").write_text(
        "stages: [build, test, deploy]\n\n"
        ".rust:\n"
        "  image: rust:1.97\n\n"
        "build:\n"
        "  extends: .rust\n"
        "  stage: build\n"
        "  script:\n"
        "    - cargo build --release\n\n"
        "test:\n"
        "  extends: .rust\n"
        "  stage: test\n"
        "  needs: [build]\n"
        "  script:\n"
        "    - cargo test\n"
    )
    (dest / "compose.yaml").write_text(
        "services:\n"
        "  api:\n"
        "    image: todo-service:latest\n"
        "    ports:\n"
        "      - \"3000:3000\"\n"
        "    \n"
        "  db:\n"
        "    image: postgres:17\n"
    )
    (dest / "VERSION").write_text("0.2.0\n")
    (dest / "Dockerfile").write_text(
        "FROM rust:1.97 AS build\n"
        "WORKDIR /src\n"
        "COPY . .\n"
        "RUN cargo build --release\n\n"
        "FROM debian:bookworm-slim\n"
        "COPY --from=build /src/target/release/todo-service /usr/local/bin/\n"
        "\n"
    )


def java_sources(dest, package="com/example/todo"):
    """A small Java service and its JUnit 5 test, under `dest`."""
    main = dest / "src" / "main" / "java" / package
    test = dest / "src" / "test" / "java" / package
    main.mkdir(parents=True)
    test.mkdir(parents=True)
    (main / "Todo.java").write_text(
        "package com.example.todo;\n\n"
        "/** A thing to do, and whether it's done. */\n"
        "public record Todo(long id, String title, boolean done) {\n"
        "    public Todo complete() {\n"
        "        return new Todo(id, title, true);\n"
        "    }\n"
        "}\n"
    )
    (main / "TodoService.java").write_text(
        "package com.example.todo;\n\n"
        "import java.util.ArrayList;\n"
        "import java.util.List;\n\n"
        "/** Keeps the todos in memory. */\n"
        "public class TodoService {\n"
        "    private final List<Todo> todos = new ArrayList<>();\n"
        "    private long nextId = 1;\n\n"
        "    public Todo add(String title) {\n"
        "        Todo todo = new Todo(nextId++, title, false);\n"
        "        todos.add(todo);\n"
        "        return todo;\n"
        "    }\n\n"
        "    public List<Todo> open() {\n"
        "        return todos.stream().filter(t -> !t.done()).toList();\n"
        "    }\n\n"
        "    public static void main(String[] args) {\n"
        "        TodoService service = new TodoService();\n"
        "        service.add(\"Write the docs\");\n"
        "        \n"
        "    }\n"
        "}\n"
    )
    (test / "TodoServiceTest.java").write_text(
        "package com.example.todo;\n\n"
        "import static org.junit.jupiter.api.Assertions.assertEquals;\n\n"
        "import org.junit.jupiter.api.Test;\n\n"
        "class TodoServiceTest {\n"
        "    @Test\n"
        "    void addedTodosAreOpen() {\n"
        "        TodoService service = new TodoService();\n"
        "        service.add(\"Ship the beta\");\n"
        "        assertEquals(1, service.open().size());\n"
        "    }\n"
        "}\n"
    )


def prepare_maven_app(dest):
    """A Maven build: the Java service, JUnit 5, Java 21."""
    java_sources(dest)
    (dest / "pom.xml").write_text(
        '<?xml version="1.0" encoding="UTF-8"?>\n'
        '<project xmlns="http://maven.apache.org/POM/4.0.0"\n'
        '         xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"\n'
        '         xsi:schemaLocation="http://maven.apache.org/POM/4.0.0 https://maven.apache.org/xsd/maven-4.0.0.xsd">\n'
        '  <modelVersion>4.0.0</modelVersion>\n'
        '  <groupId>com.example</groupId>\n'
        '  <artifactId>todo</artifactId>\n'
        '  <version>0.2.0</version>\n'
        '  <packaging>jar</packaging>\n\n'
        '  <properties>\n'
        '    <maven.compiler.release>21</maven.compiler.release>\n'
        '    <project.build.sourceEncoding>UTF-8</project.build.sourceEncoding>\n'
        '  </properties>\n\n'
        '  <dependencies>\n'
        '    <dependency>\n'
        '      <groupId>org.junit.jupiter</groupId>\n'
        '      <artifactId>junit-jupiter</artifactId>\n'
        '      <version>5.11.4</version>\n'
        '      <scope>test</scope>\n'
        '    </dependency>\n'
        '  </dependencies>\n\n'
        '  <build>\n'
        '    <plugins>\n'
        '      <plugin>\n'
        '        <groupId>org.apache.maven.plugins</groupId>\n'
        '        <artifactId>maven-surefire-plugin</artifactId>\n'
        '        <version>3.5.2</version>\n'
        '      </plugin>\n'
        '    </plugins>\n'
        '  </build>\n'
        '</project>\n'
    )


def prepare_python_app(dest):
    """A small Python project: a pyproject.toml and a module."""
    (dest / "todo").mkdir(parents=True)
    (dest / "pyproject.toml").write_text(
        "[project]\n"
        'name = "todo"\n'
        'version = "0.2.0"\n'
        'requires-python = ">=3.11"\n'
        "dependencies = []\n"
    )
    (dest / "todo" / "__init__.py").write_text("")
    (dest / "todo" / "store.py").write_text(
        "from dataclasses import dataclass, field\n\n\n"
        "@dataclass\n"
        "class Todo:\n"
        '    """A thing to do, and whether it\'s done."""\n\n'
        "    title: str\n"
        "    done: bool = False\n\n\n"
        "@dataclass\n"
        "class Store:\n"
        "    todos: list[Todo] = field(default_factory=list)\n\n"
        "    def add(self, title: str) -> Todo:\n"
        "        todo = Todo(title)\n"
        "        self.todos.append(todo)\n"
        "        return todo\n\n"
        "    def open(self) -> list[Todo]:\n"
        "        return [t for t in self.todos if not t.done]\n\n\n"
        'if __name__ == "__main__":\n'
        "    store = Store()\n"
        '    store.add("Write the docs")\n'
        "    \n"
    )


def prepare_anchor_app(dest):
    """An Anchor workspace with one program, for the Anchor page."""
    prog = dest / "programs" / "todo"
    (prog / "src").mkdir(parents=True)
    (dest / "Anchor.toml").write_text(
        "[toolchain]\n"
        'package_manager = "yarn"\n\n'
        "[programs.devnet]\n"
        'todo = "Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS"\n\n'
        "[provider]\n"
        'cluster = "devnet"\n'
        'wallet = "~/.config/solana/id.json"\n\n'
        "[scripts]\n"
        'test = "yarn run ts-mocha -p ./tsconfig.json -t 1000000 tests/**/*.ts"\n\n'
    )
    (dest / "Cargo.toml").write_text(
        "[workspace]\n"
        'members = ["programs/*"]\n'
        'resolver = "2"\n'
    )
    (prog / "Cargo.toml").write_text(
        "[package]\n"
        'name = "todo"\n'
        'version = "0.1.0"\n'
        'edition = "2021"\n\n'
        "[lib]\n"
        'crate-type = ["cdylib", "lib"]\n'
    )
    (prog / "src" / "lib.rs").write_text(
        "// declare_id!(\"Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS\");\n\n"
        "pub fn add(count: u64) -> u64 {\n"
        "    count + 1\n"
        "}\n"
    )


def prepare_go_app(dest):
    """A Go module with a dependency and a test."""
    (dest / "store").mkdir(parents=True)
    (dest / "go.mod").write_text(
        "module example.com/todo\n\n"
        "go 1.23\n\n"
        "require github.com/google/uuid v1.6.0\n"
    )
    (dest / "go.sum").write_text(
        "github.com/google/uuid v1.6.0 h1:NIvaJDMOsjHA8n1jAhLSgzrAzy1Hgr+hNrb57e+94F0=\n"
        "github.com/google/uuid v1.6.0/go.mod h1:TIyPZe4MgqvfeYDBFedMoGGpEw/LqOeaOT+nhxU+yHo=\n"
    )
    (dest / "store" / "store.go").write_text(
        "// Package store keeps todos in memory.\n"
        "package store\n\n"
        "import \"github.com/google/uuid\"\n\n"
        "// Todo is a thing to do.\n"
        "type Todo struct {\n"
        "\tID    uuid.UUID\n"
        "\tTitle string\n"
        "\tDone  bool\n"
        "}\n\n"
        "// Store holds the todos.\n"
        "type Store struct {\n"
        "\ttodos []Todo\n"
        "}\n\n"
        "// Add adds a todo and returns it.\n"
        "func (s *Store) Add(title string) Todo {\n"
        "\tt := Todo{ID: uuid.New(), Title: title}\n"
        "\ts.todos = append(s.todos, t)\n"
        "\treturn t\n"
        "}\n"
    )
    (dest / "main.go").write_text(
        "package main\n\n"
        "import (\n"
        "\t\"fmt\"\n\n"
        "\t\"example.com/todo/store\"\n"
        ")\n\n"
        "func main() {\n"
        "\tvar s store.Store\n"
        "\tt := s.Add(\"Write the docs\")\n"
        "\tfmt.Println(t.Title)\n"
        "\t\n"
        "}\n"
    )


def prepare_dotnet_app(dest):
    """A .NET solution with a console app, restored."""
    dest.mkdir(parents=True)
    env = dict(os.environ, DOTNET_CLI_TELEMETRY_OPTOUT="1", DOTNET_NOLOGO="1")
    run = lambda *a: subprocess.run(["dotnet", *a], cwd=dest, env=env, check=True, stdout=subprocess.DEVNULL)
    run("new", "sln", "-n", "Todo", "--format", "sln")
    run("new", "console", "-n", "Todo.App", "-o", "Todo.App")
    run("sln", "Todo.sln", "add", "Todo.App/Todo.App.csproj")
    (dest / "Todo.App" / "Program.cs").write_text(
        "namespace Todo.App;\n\n"
        "public record TodoItem(int Id, string Title, bool Done);\n\n"
        "public static class Program\n"
        "{\n"
        "    public static void Main()\n"
        "    {\n"
        "        var todos = new List<TodoItem> { new(1, \"Write the docs\", false) };\n"
        "        \n"
        "    }\n"
        "}\n"
    )
    run("restore")


PROJECTS = {
    "dotnet-app": prepare_dotnet_app,
    "go-app": prepare_go_app,
    "anchor-app": prepare_anchor_app,
    "python-app": prepare_python_app,
    "maven-app": prepare_maven_app,
    "ci": prepare_ci,
    "shop": prepare_shop,
    "web": prepare_web,
    "todo-service": prepare_todo_service,
    "shaders": prepare_shaders,
    "greeter": prepare_greeter,
    "notes": prepare_notes,
    "previews": prepare_previews,
}


# Tools OxIDE downloads when you agree, put in a shot's data folder first
# (`tools = ["plantuml"]`) so no prompt shows: the crate's own description
# of the download (its folder in `downloads/`, address, checksum and the
# paths it prunes), read from its source so they can't drift.
TOOLS = {
    "plantuml": ("crates/oxide-lang-plantuml/src/tooling/plantuml.rs", "plantuml-mit-1.2026.10"),
    "intellij": ("crates/oxide-lang-java/src/server.rs", "ideaIC-2026.3.0.1"),
}


def tool_spec(name):
    """(folder, url, checksum, prune) of a tool, from its crate's source."""
    source, folder = TOOLS[name]
    text = (REPO / source).read_text()
    at = text.index(f'folder: "{folder}"')
    block = text[at:text.index("\n    }\n}", at)]
    url = re.search(r'url: "([^"]+)"', block).group(1)
    checksum = re.search(r'checksum: "([0-9a-f]+)"', block).group(1)
    prune_block = re.search(r"prune: vec!\[(.*?)\]", block, re.S)
    prune = re.findall(r'"([^"]+)"', prune_block.group(1)) if prune_block else []
    return folder, url, checksum, prune


# Where tools are kept between runs (they're big: IntelliJ's platform is
# 660 MB): the user's cache folder, never the repository.
TOOL_CACHE = Path.home() / "Library" / "Caches" / "oxide-docs-shots" / "tools"


def fetch_tool(name, work):
    """A tool, downloaded and laid out once as OxIDE lays it out (checked,
    unpacked, its one top folder taken, pruned, marked complete), shared by
    every shot that uses it; its folder."""
    folder, url, checksum, prune = tool_spec(name)
    done = TOOL_CACHE / folder
    if (done / ".complete").exists():
        return done
    archive = TOOL_CACHE / url.rsplit("/", 1)[1]
    archive.parent.mkdir(parents=True, exist_ok=True)
    print(f"shoot: downloading {url}")
    subprocess.run(["curl", "-sSfL", "-o", str(archive), url], check=True)
    algo = "512" if len(checksum) == 128 else "256"
    got = subprocess.run(["shasum", "-a", algo, str(archive)], capture_output=True, text=True, check=True).stdout.split()[0]
    if got != checksum:
        sys.exit(f"shoot: {url}: checksum {got}, expected {checksum}")
    staging = TOOL_CACHE / f"{folder}.unpacking"
    shutil.rmtree(staging, ignore_errors=True)
    staging.mkdir()
    if url.endswith((".tar.gz", ".tgz")):
        subprocess.run(["tar", "-xzf", str(archive), "-C", str(staging)], check=True)
    else:
        subprocess.run(["unzip", "-q", str(archive), "-d", str(staging)], check=True)
    archive.unlink()
    entries = [e for e in staging.iterdir() if e.name != "__MACOSX"]
    top = entries[0] if len(entries) == 1 and entries[0].is_dir() else staging
    for p in prune:
        shutil.rmtree(top / p, ignore_errors=True)
        (top / p).unlink(missing_ok=True)
    top.rename(done)
    shutil.rmtree(staging, ignore_errors=True)
    (done / ".complete").write_text(checksum)
    return done


def input_ms(script):
    """How long a snapshot input script takes: its waits, and about a frame
    a step (steps between waits run together; counting more made a long
    script's video start late, D-1067)."""
    steps = [x for x in script.split(";") if x.strip()]
    waits = sum(int(x[5:]) for x in steps if x.startswith("wait:"))
    return waits + 16 * len(steps)


def snapshot_wait(shot):
    """OXIDE_SNAPSHOT_WAIT for a shot: the input starts halfway through it,
    so the first half lets the project settle (`settle` seconds: its
    language server's answers) and the second holds the input and a moment
    after it (a video's input ends with what it records, so just after)."""
    after = 0.5 if shot.get("video") else 1.5
    half = max(float(shot["settle"]), input_ms(shot.get("input", "")) / 1000 + after)
    return round(2 * half, 1)


def encode_video(frames, out, crop, size):
    """A recorded shot's frames (OXIDE_SNAPSHOT_FRAMES: frame-N.png and
    frames.txt, each frame's time) to an H.264 MP4 at 30 frames a second,
    each frame held as long as it was on screen, cropped to `crop` (logical
    px; the frames' scale is worked out from their size, as it follows the
    display's)."""
    listed = [line.split() for line in (frames / "frames.txt").read_text().splitlines() if line.strip()]
    if len(listed) < 2:
        raise RuntimeError(f"{frames}: only {len(listed)} frame(s) recorded")
    width = int(subprocess.run(["sips", "-g", "pixelWidth", str(frames / listed[0][0])], capture_output=True, text=True, check=True).stdout.split()[-1])
    scale = width / int(size.split("x")[0])
    x, y, w, h = (crop or [0, 0, *map(int, size.split("x"))])
    # H.264 wants even sizes.
    px = [round(x * scale), round(y * scale), round(w * scale) // 2 * 2, round(h * scale) // 2 * 2]
    concat = frames / "frames.ffconcat"
    lines = ["ffconcat version 1.0"]
    for i, (name, t) in enumerate(listed):
        hold = (float(listed[i + 1][1]) - float(t)) if i + 1 < len(listed) else 1 / 30
        lines += [f"file '{name}'", f"duration {max(hold, 0.001):.4f}"]
    # The last frame once more: the concat demuxer ignores the final duration.
    lines.append(f"file '{listed[-1][0]}'")
    concat.write_text("\n".join(lines) + "\n")
    subprocess.run(
        ["ffmpeg", "-y", "-loglevel", "error", "-f", "concat", "-safe", "0", "-i", str(concat),
         "-vf", f"crop={px[2]}:{px[3]}:{px[0]}:{px[1]},fps=30",
         "-c:v", "libx264", "-preset", "slow", "-crf", "22", "-pix_fmt", "yuv420p",
         "-movflags", "+faststart", "-an", str(out)],
        check=True,
    )


def draw_figure(shot, theme, out):
    """A drawn figure (`figure = "figures/NAME.svg"`): the SVG in the figures'
    style (figures/style.css) with the theme's colours, at 2x, by
    rsvg-convert (`brew install librsvg`). The fonts are Inter and JetBrains
    Mono, as installed on this computer."""
    css = (HERE / "figures" / "style.css").read_text()
    css = re.sub(r"/\*.*?\*/", "", css, flags=re.S)
    blocks = dict(re.findall(r"^(\.tw(?:\.dark)?) \{\n(.*?)^\}\n", css, flags=re.S | re.M))
    rules = re.sub(r"^\.tw(?:\.dark)? \{\n.*?^\}\n", "", css, flags=re.S | re.M)
    colours = dict(re.findall(r"(--[\w-]+):\s*([^;]+);", blocks[".tw"]))
    if theme == "dark":
        colours.update(re.findall(r"(--[\w-]+):\s*([^;]+);", blocks[".tw.dark"]))

    def colour(m):
        if m.group(1) not in colours:
            raise RuntimeError(f"figures/style.css: no {m.group(1)}")
        return colours[m.group(1)]

    rules = re.sub(r"var\((--[\w-]+)\)", colour, rules)
    svg = (HERE / shot["figure"]).read_text()
    # `xml:space`: rsvg-convert keeps spaces only for it, not `white-space: pre`.
    svg, n = re.subn(
        r"<svg\b([^>]*)>",
        lambda m: f'<svg{m.group(1)} xml:space="preserve">\n<style>{rules}</style>',
        svg,
        count=1,
    )
    if n != 1:
        raise RuntimeError(f'{shot["figure"]}: no <svg>')
    try:
        subprocess.run(
            ["rsvg-convert", "--zoom", str(SCALE), "--output", str(out), "/dev/stdin"],
            input=svg.encode(), check=True, capture_output=True,
        )
    except FileNotFoundError:
        raise RuntimeError("no rsvg-convert: brew install librsvg") from None
    except subprocess.CalledProcessError as e:
        raise RuntimeError(e.stderr.decode()[-2000:]) from None


def crates_with_images():
    """(crate dir, images dir, shots.rs) for every crate that keeps screenshots."""
    out = []
    for crate in sorted((REPO / "crates").iterdir()):
        for images, shots in [("src/docs/images", "src/docs/shots.rs"), ("docs/images", "docs/shots.rs")]:
            if (crate / shots).exists():
                out.append((crate, crate / images, crate / shots))
    return out


def write_shots_rs(crate, images, shots_rs, manifest):
    """A crate's list of screenshots, from the pictures it has (both themes),
    with their videos' folder (from the repository's root) where they have
    one: `oxide docs export` copies the videos from there, as the binary
    doesn't carry them (D-1064)."""
    pages = {s["name"]: s["page"] for s in manifest}
    names = sorted({p.name.split(".")[0] for p in images.glob("*.light.png")}) if images.exists() else []
    rel = os.path.relpath(images, shots_rs.parent)
    use = "super::screenshot::Screenshot" if crate.name == "oxide-workbench" else "oxide_workbench::docs::Screenshot"
    lines = [
        "// This crate's documentation screenshots (D-1045). Written by",
        "// tools/docs-screenshots (`python3 tools/docs-screenshots/shoot.py`): don't",
        "// edit by hand.",
        "",
        f"use {use};",
        "",
    ]
    if not names:
        lines.append("pub const SCREENSHOTS: &[Screenshot] = &[];")
    else:
        lines.append("pub const SCREENSHOTS: &[Screenshot] = &[")
        for n in names:
            if n not in pages:
                sys.exit(f"shoot: {images}/{n}.light.png is in no shot of shots.toml")
            if not (images / f"{n}.dark.png").exists():
                sys.exit(f"shoot: {images}/{n}.dark.png is missing")
            videos = [(images / f"{n}.{t}.mp4").exists() for t in THEMES]
            if any(videos) and not all(videos):
                sys.exit(f"shoot: {images}/{n}: a video in one theme but not the other")
            video = f'Some("{os.path.relpath(images, REPO)}")' if all(videos) else "None"
            lines += [
                "    Screenshot {",
                f'        page: "{pages[n]}",',
                f'        name: "{n}",',
                f'        light: include_bytes!("{rel}/{n}.light.png"),',
                f'        dark: include_bytes!("{rel}/{n}.dark.png"),',
                f"        video: {video},",
                "    },",
            ]
        lines.append("];")
    shots_rs.write_text("\n".join(lines) + "\n")
    # As `cargo fmt` would leave it, so a run changes only what changed.
    subprocess.run(["rustfmt", "--edition", "2024", str(shots_rs)], check=False)


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("names", nargs="*", help="shots to take (all if none)")
    ap.add_argument("--raw", metavar="DIR", help="write uncropped frames here instead (finding crops)")
    ap.add_argument("--theme", choices=["light", "dark", "both"], default="both")
    ap.add_argument("--jobs", type=int, default=3, help="snapshots at once")
    ap.add_argument("--list", action="store_true")
    args = ap.parse_args()

    manifest = tomllib.loads((HERE / "shots.toml").read_text())
    defaults = manifest.get("defaults", {})
    shots = [dict(defaults, **s) for s in manifest["shot"]]
    names = [s["name"] for s in shots]
    if len(set(names)) != len(names):
        sys.exit("shoot: two shots have the same name")
    if args.list:
        for s in shots:
            print(f'{s["name"]:32} {s["page"]}#{s.get("section", "")}')
        return
    unknown = set(args.names) - set(names)
    if unknown:
        sys.exit(f"shoot: no such shot: {', '.join(sorted(unknown))}")
    todo = [s for s in shots if not args.names or s["name"] in args.names]

    # Drawn figures aren't taken from OxIDE: they're drawn now.
    figures = [s for s in todo if s.get("figure")]
    todo = [s for s in todo if not s.get("figure")]
    themes = list(THEMES) if args.theme == "both" else [args.theme]
    failed = []
    for shot in figures:
        for theme in themes:
            if args.raw:
                out = Path(args.raw) / f'{shot["name"]}.{theme}.png'
            else:
                out = REPO / shot["crate"] / shot["images"] / f'{shot["name"]}.{theme}.png'
            out.parent.mkdir(parents=True, exist_ok=True)
            try:
                draw_figure(shot, theme, out)
            except RuntimeError as e:
                failed.append(f'{shot["name"]} ({theme}): {e}')
    drawn = len(figures) * len(themes) - len(failed)

    target = Path(os.environ.get("CARGO_TARGET_DIR", REPO / "target"))
    oxide = target / "release" / "oxide"
    if todo and not oxide.exists():
        sys.exit(f"shoot: no {oxide}: cargo build --release -p oxide-app")

    # Its real path (/private/var/…): OxIDE shows the projects' paths
    # through the home folder there, as `~/code/…`.
    work = Path(tempfile.mkdtemp(prefix="oxide-docs-shots-")).resolve()
    try:
        frame = work / "frame"
        subprocess.run(["swiftc", "-O", "-o", str(frame), str(HERE / "frame.swift")], check=True)
        # Each shot gets a fresh copy (the IDE saves what it touches); the
        # language servers' builds are shared, so only the first waits.
        pristine = {}
        for p in sorted({s["project"] for s in todo if s.get("project")}):
            pristine[p] = work / "pristine" / p
            PROJECTS[p](pristine[p])
        shared_target = work / "cargo-target"
        tools = {t: fetch_tool(t, work) for s in todo for t in s.get("tools", [])}

        def take(shot, theme):
            run = work / "runs" / f'{shot["name"]}-{theme}'
            state = run / "state"
            state.mkdir(parents=True)
            # In English (US), as the pages are written, whatever this
            # computer's language (D-1063). Rust analyzed by rust-analyzer,
            # installed with Rust, as the pictures show it: Rust Glancer,
            # the default (D-1071), would first ask to download (D-1074).
            # No notice of a newer toolchain than this computer's.
            settings = (
                f'[appearance]\ntheme = "{THEMES[theme]}"\nlanguage = "en-US"\n'
                '[rust]\nserver = "rust-analyzer"\ntoolchain.check_updates = false\n'
                + shot.get("settings", "")
            )
            # Tools as OxIDE keeps them once downloaded, shared.
            for tool in shot.get("tools", []):
                (state / "downloads").mkdir(exist_ok=True)
                (state / "downloads" / tools[tool].name).symlink_to(tools[tool])
            (state / "settings.toml").write_text(settings)
            argv = [str(oxide), "--snapshot", str(run / "shot.png")]
            # A home of its own, so paths read `~/code/todo-service` (OxIDE
            # shows the home folder as `~`), not the temporary folder's.
            home = run / "home"
            home.mkdir()
            # A shell prompt of its own: macOS's /etc/zshrc would show this
            # computer's and its user's names in the Terminal.
            (home / ".zshrc").write_text("PROMPT='%1~ %# '\nunsetopt PROMPT_SP\n")
            # Files the shot needs in the home folder (another editor's
            # settings for Import Settings to find, say).
            for rel, text in shot.get("files", {}).items():
                f = home / rel
                f.parent.mkdir(parents=True, exist_ok=True)
                f.write_text(text)
            # Recent projects for the welcome screen: folders under the home,
            # each a Git repository on its branch (`name` or `name@branch`).
            if shot.get("recent"):
                listed = []
                for entry in shot["recent"]:
                    name, _, branch = entry.partition("@")
                    folder = home / "code" / name
                    folder.mkdir(parents=True)
                    git(folder, "init", "-q", "-b", branch or "main")
                    git(folder, "commit", "-q", "--allow-empty", "-m", "Start", date="2026-11-01T09:00:00+01:00")
                    listed.append(str(folder))
                (state / "recent.json").write_text(json.dumps({"version": 1, "projects": listed}))
            if shot.get("project"):
                project = home / "code" / shot["project"]
                shutil.copytree(pristine[shot["project"]], project, symlinks=True)
                argv.append(str(project))
                argv += [str(project / f) for f in shot.get("open", [])]
            else:
                argv.append("--welcome")
            env = dict(
                os.environ,
                OXIDE_STATE_DIR=str(state),
                OXIDE_SNAPSHOT_SIZE=shot["size"],
                # At 2x whichever screen is the main one (D-1064).
                OXIDE_SNAPSHOT_SCALE=str(SCALE),
                OXIDE_SNAPSHOT_WAIT=str(snapshot_wait(shot)),
                CARGO_TARGET_DIR=str(shared_target),
                HOME=str(home),
                # The real toolchains, wherever HOME is.
                CARGO_HOME=os.environ.get("CARGO_HOME", str(Path.home() / ".cargo")),
                RUSTUP_HOME=os.environ.get("RUSTUP_HOME", str(Path.home() / ".rustup")),
                **GIT_ENV,
            )
            if shot.get("input"):
                env["OXIDE_SNAPSHOT_INPUT"] = shot["input"]
            # More environment for the shot (`~` is your home, not the
            # shot's): where a tool keeps what lives under the home folder.
            for k, v in shot.get("env", {}).items():
                v = v.replace("~", str(Path.home())).replace("$REPO", str(REPO))
                env[k] = v.replace("$PATH", env.get("PATH", ""))
            if shot.get("trust"):
                env["OXIDE_SNAPSHOT_TRUST"] = shot["trust"]
            frames = run / "frames"
            if shot.get("video") and not args.raw:
                env["OXIDE_SNAPSHOT_FRAMES"] = str(frames)
                env["OXIDE_SNAPSHOT_FRAMES_FROM"] = str(max(0.0, snapshot_wait(shot) - float(shot["video"])))
            r = subprocess.run(argv, env=env, capture_output=True, text=True, timeout=600)
            png = run / "shot.png"
            # A dialog in a window of its own (shot-window-N.png), or another
            # top-level window (shot-top-N.png): the newest.
            pattern = {"dialog": "shot-window-*.png", "top": "shot-top-*.png"}.get(shot.get("window", ""))
            if pattern:
                found = sorted(run.glob(pattern), key=lambda p: int(p.stem.rsplit("-", 1)[1]))
                png = found[-1] if found else run / "no-window.png"
            if not png.exists():
                return f'{shot["name"]} ({theme}): no picture\n{r.stderr[-2000:]}'
            if args.raw:
                out = Path(args.raw) / f'{shot["name"]}.{theme}.png'
                out.parent.mkdir(parents=True, exist_ok=True)
                subprocess.run([str(frame), str(png), str(out), str(SCALE)], check=True)
            else:
                images = REPO / shot["crate"] / shot["images"]
                images.mkdir(parents=True, exist_ok=True)
                out = images / f'{shot["name"]}.{theme}.png'
                crop = [str(v) for v in shot.get("crop", [])]
                subprocess.run([str(frame), str(png), str(out), str(SCALE), *crop], check=True)
                if shot.get("video"):
                    if not (frames / "frames.txt").exists():
                        return f'{shot["name"]} ({theme}): no frames recorded\n{r.stderr[-2000:]}'
                    try:
                        encode_video(frames, images / f'{shot["name"]}.{theme}.mp4', shot.get("crop"), shot["size"])
                    except (RuntimeError, subprocess.CalledProcessError) as e:
                        return f'{shot["name"]} ({theme}): {e}'
            return None

        # The first of each project alone: its language server's build fills
        # the shared target before the rest start.
        jobs = [(s, t) for s in todo for t in themes]
        taken = len(failed)
        if jobs:
            first = take(*jobs[0])
            if first:
                failed.append(first)
            with ThreadPoolExecutor(max_workers=args.jobs) as pool:
                for result in pool.map(lambda j: take(*j), jobs[1:]):
                    if result:
                        failed.append(result)
        for f in failed:
            print(f"shoot: {f}", file=sys.stderr)
        if figures:
            print(f"{drawn} of {len(figures) * len(themes)} figure(s) drawn")
        print(f"{len(jobs) - (len(failed) - taken)} of {len(jobs)} picture(s) taken")
        if not args.raw:
            for crate, images, shots_rs in crates_with_images():
                write_shots_rs(crate, images, shots_rs, shots)
        sys.exit(1 if failed else 0)
    finally:
        shutil.rmtree(work, ignore_errors=True)


if __name__ == "__main__":
    main()
