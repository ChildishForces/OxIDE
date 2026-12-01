---
id: http-client
title: HTTP Client
group: Languages
order: 62
summary: Request files (.http, .rest) as IntelliJ's HTTP Client runs them: a ▶ per request and Run All, the response in the Run window formatted and highlighted, the response history and Compare with Previous, environments and variables with completion, cURL both ways, and HTTP scratch files.
---
A request file (`.http` or `.rest`) holds HTTP requests to send from the editor, written as IntelliJ's HTTP Client writes them. OxIDE sends them itself: there's nothing to install, and nothing about you goes with them but what the file says (OxIDE's own `User-Agent` unless you set one).

## Writing requests

```http
@host = https://api.example.org

### Get a user
GET {{=host}}/users/1
Accept: application/json

### Make one
# @name create
POST {{=host}}/users
Content-Type: application/json

{
  "name": "Ada"
}
```

- A request is its method and URL (`GET` if you leave the method out), then its headers, a blank line and its body. Indented lines after the URL continue it (long query strings).
- `###` separates requests; the text after it names the request, as does a `# @name` comment.
- A body can come from a file: `< ./body.json`, or `<@ ./body.json` to put variables into it first. Multipart bodies take `< file` parts too.
- `>> ./out.json` writes the response to a file as well (`>>!` replaces it).
- Comment tags before the request change how it's sent: `# @no-redirect` (show the 3xx itself), `# @no-log` (keep it out of the history), `# @timeout 5 s`, `# @connection-timeout 2 s`, `# @no-auto-encoding` (send the URL as written).
- {{action:http.addRequest}} (the toolbar's **Add Request**) adds one of IntelliJ's templates: GET, POST with JSON, text or form bodies, multipart, with authorization.

Completion offers methods at the start of a request, header names, common `Content-Type` and `Accept` values, and variables inside double braces. Hovering a variable shows its value in each environment; Go to Declaration goes to its `@name =` line or its entry in the environment file.

## Running requests

- Click the ▶ beside a request (or press {{action:run.runContext}} with the caret in it) to send it. It becomes a temporary **HTTP Request** run configuration named `file | request`, which you can save and edit like any other (see [Run configurations](doc:run-configurations)): its file, its request (empty for all) and its environment (empty for the one chosen in the editor).
- The toolbar over a request file's editor has **Run All Requests in File** (the ▶ on its left), which sends them one after another.
- Stop ends a run between requests.

The answer shows in the Run window as IntelliJ shows it: the request, the status line and headers, the body (JSON, XML and HTML formatted and highlighted; binary bodies by their size), where the response file went (a link that opens it), and the summary line: `Response code: 200 (OK); Time: 45ms (45 ms); Content length: 289 bytes (289 B)`. A request that can't be sent (a variable nothing defines, a host that can't be reached) says why in red.

Handler and pre-request scripts (`> {% … %}`, `< {% … %}`) are JavaScript, which OxIDE doesn't run: a request with one is sent, and the run says its scripts were skipped.

## The response history

Every response (unless the request says `# @no-log`) is kept, outside the project, in OxIDE's data folder for the project: a file per response named `2024-03-01T101010.200.json` (date, time, status and type) and `http-requests-log.http`, the last 50 requests with their responses, newest first. The toolbar's **Open Log** opens it.

In a scratch file, each run adds a `<> file` line under its request, newest first, as IntelliJ does. Go to Declaration on one opens the response; the gutter's compare icon beside one compares it with the response before it.

## Environments and variables

- **In-place variables:** `@name = value` lines in the file, usable below them as `{{=name}}`.
- **Environments:** `http-client.env.json` beside the request file (or in a folder above it, up to the project's root; the nearest wins) defines named environments of variables; environments defined elsewhere in the project are offered too, so a scratch file can use the project's. `http-client.private.env.json` beside it holds secrets (keep it out of version control) and wins over it. A `$shared` environment's variables are in every environment.

  ```json
  {
    "dev": { "host": "http://localhost:8080" },
    "prod": { "host": "https://api.example.org" }
  }
  ```

- **Choosing one:** the toolbar's **Run with:** lists No Environment and the environments the files define; the choice is kept for each file. The toolbar's **Environments** and **Private** open the two files (made from a template when missing).
- **Dynamic variables:** `{{=$uuid}}` (or `$random.uuid`), `{{=$timestamp}}`, `{{=$isoTimestamp}}`, `{{=$randomInt}}`, `{{=$random.integer(1, 10)}}`, `{{=$random.float(0, 1)}}`, `{{=$random.alphabetic(8)}}`, `{{=$random.alphanumeric(8)}}`, `{{=$random.hexadecimal(8)}}`, `{{=$random.email}}`, and the system's environment: `{{=$env.HOME}}` (or `$processEnv.HOME`). `{{=$projectRoot}}` and `{{=$historyFolder}}` are the project's folder and its history's.
- A request with a variable nothing defines isn't sent: the run says which.

## cURL

- **Paste a cURL command** into a request file and it becomes a request, the command kept above it as a comment. **Paste as Plain Text** pastes it as it is.
- {{action:http.convertFromCurl}} (the toolbar's **Convert cURL**) asks for a command (the clipboard's, if it holds one) and adds its request.
- {{action:http.copyAsCurl}} puts the request at the caret on the clipboard as a cURL command, its variables filled in from the chosen environment.

## HTTP scratch files

{{action:ide.newScratchFile}} ▸ **HTTP Request** makes a request file among your scratch files, outside any project (see [Scratch files](doc:project-view#scratch-files)). It runs as any request file does, with the open project's environments.
