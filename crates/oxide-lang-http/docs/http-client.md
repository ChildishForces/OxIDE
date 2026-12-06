---
id: http-client
title: HTTP Client
group: Languages
order: 62
summary: Request files (.http, .rest) as IntelliJ's HTTP Client runs them: a ▶ per request and Run All, response handler and pre-request scripts in JavaScript with tests, the response in the Run window formatted and highlighted, the response history and Compare with Previous, environments and variables with completion, cURL both ways, and HTTP scratch files.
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
- `Authorization: Basic user password` is sent encoded, as IntelliJ does; `Authorization: Digest user password` isn't sent as written: OxIDE answers the server's Digest challenge (MD5 or SHA-256) with them.
- Comment tags before the request change how it's sent: `# @no-redirect` (show the 3xx itself), `# @no-log` (keep it out of the history), `# @no-cookie-jar` (no cookies sent from the jar or kept from the answer), `# @timeout 5 s`, `# @connection-timeout 2 s`, `# @delay 500` (wait that many milliseconds first, or `2 s`), `# @no-auto-encoding` (send the URL as written).
- **HTTP/2:** end the request line with `HTTP/2` to ask an `https` server for HTTP/2 (HTTP/1.1 if it doesn't speak it), or `HTTP/2 (Prior Knowledge)` to speak HTTP/2 at once (to a plain `http` server too). Without it, HTTP/1.1. Through a proxy, HTTP/1.1 is used.
- {{action:http.addRequest}} (the toolbar's **Add Request**) adds one of IntelliJ's templates: GET, POST with JSON, text or form bodies, multipart, with authorization.

Completion offers methods at the start of a request, header names, common `Content-Type` and `Accept` values, and variables inside double braces. Hovering a header's name shows what it's for, with a link to MDN's page (completion shows the same beside each name); hovering a variable shows its value in each environment; Go to Declaration goes to its `@name =` line or its entry in the environment file.

- **Reformat Code** ({{action:editor.reformatCode}}) tidies a request file: `@name = value`, one space between a request's method, URL and version, headers as `Name: value`, a blank line before each `###`, JSON bodies indented two spaces (keys keep their order, and `{{=variables}}` used as values stay as they are), and no trailing spaces outside bodies.
- **Live templates:** type an abbreviation and press Tab: `gtr` (a GET request), `gtrp` (GET with query parameters), `ptr` (POST with a JSON body), `ptrp` (POST with form parameters), `mptr` (a multipart POST), `fptr` (a file upload). They're in **Settings ▸ Editor ▸ Live Templates ▸ HTTP Request**, where you can change them or add your own.
- **Methods:** any word in capitals is a method, so WebDAV's `PROPFIND` or a server's own methods are sent as written.
- **Move HTTP Requests…** (Refactor menu, {{action:refactoring.refactorThis}}) moves the request at the caret, or those the selection touches, to another request file (new, or added at its end), copying the in-place variables they use when that file doesn't define them.

![Completion of a request's headers in an .http file, with MDN's description of the one selected](screenshot:http-completion)

## Running requests

- Click the ▶ beside a request (or press {{action:run.runContext}} with the caret in it) to send it. It becomes a temporary **HTTP Request** run configuration named `file | request`, which you can save and edit like any other (see [Run configurations](doc:run-configurations)): its file, its request (empty for all) and its environment (empty for the one chosen in the editor).
- The toolbar over a request file's editor has **Run All Requests in File** (the ▶ on its left), which sends them one after another.
- Stop ends a run at once, even mid-request; nothing of a stopped request is written. A request takes at most 10 minutes altogether, besides its `@timeout` between packets.

The answer shows in the Run window as IntelliJ shows it: the request, the status line and headers, the body (JSON, XML and HTML formatted and highlighted; binary bodies by their size), where the response file went (a link that opens it), and the summary line: `Response code: 200 (OK); Time: 45ms (45 ms); Content length: 289 bytes (289 B)`. A body over 1 MB shows its first megabyte and says so: all of it is in the response file. A request that can't be sent (a variable nothing defines, a host that can't be reached) says why in red.

## Cookies

Cookies servers set are kept for the project and sent back with later requests to the same site, as a browser would (by domain, path, `Secure` and expiry), after any `Cookie` header the request writes itself. Those that last beyond the session are kept in the project's history folder, in `http-client.cookies`; session cookies last until OxIDE quits. `# @no-cookie-jar` leaves a request out, and {{action:http.clearCookies}} forgets them all.

## WebSocket requests

```http
WEBSOCKET ws://localhost:8080/chat
Authorization: Bearer {{=token}}

===
{"type": "hello"}
=== wait-for-server
{"type": "next"}
```

`WEBSOCKET` opens a connection (`ws://`, or `wss://` over TLS) with the request's headers, then sends the body's messages, each after a `===` line; after `=== wait-for-server`, the next message waits for one from the server. The Run window shows what's sent (→) and what comes back (←, JSON formatted) until the server closes the connection or you press Stop.

## GraphQL requests

```http
GRAPHQL https://api.example.org/graphql

query ($id: ID!) {
  user(id: $id) { name }
}

{
  "id": "42"
}
```

`GRAPHQL` sends the body's query, and the JSON object after a blank line as its variables, as a POST of GraphQL's JSON (`{"query": …, "variables": …}`); the answer shows as any request's. To a `ws://` or `wss://` address it's a subscription, over `graphql-transport-ws` (or the older `graphql-ws`, if that's what the server speaks): each result shows as it comes, until the server completes it or you press Stop.

## Certificates and proxies

An environment's `SSLConfiguration` gives a client certificate to offer, and whether to check the server's:

```json
{
  "dev": {
    "SSLConfiguration": {
      "clientCertificate": "certs/client.pem",
      "clientCertificateKey": "certs/client.key",
      "verifyHostCertificate": false
    }
  }
}
```

The certificate and key are PEM files, found from the request file's folder, then the project's; with no key file, the key is read from the certificate's. Keys with a passphrase, and PKCS #12 files, aren't read: the run says how to convert them. `verifyHostCertificate: false` accepts any server certificate (a test server's own); leave it out otherwise. Requests go through the proxy set in **Settings ▸ Appearance & Behavior ▸ System Settings ▸ HTTP Proxy** (by default the system's environment's).

## Scripts

A request can have JavaScript run before it's sent (a **pre-request script**, `<`) and after its answer comes (a **response handler**, `>`), written in place between `{%` and `%}` or kept in a `.js` file, as IntelliJ's HTTP Client runs them:

```http
< {%
  request.variables.set("id", "42")
%}
GET {{=host}}/users/{{=id}}

> {%
  client.test("Found", () => {
    client.assert(response.status === 200, "Expected 200")
  })
  client.global.set("token", response.body.token)
%}

### Another, with its handler in a file
GET {{=host}}/me
Authorization: Bearer {{=token}}

> ./check-me.js
```

What scripts can use (IntelliJ's API):

- **`client`:** `client.global.set(name, value)`, `get`, `isEmpty`, `clear`, `clearAll`: variables kept until OxIDE quits, usable in later requests as `{{=name}}`. `client.global.headers.set(name, value)` and `clear(name)`: a header sent with every later request (one a request writes itself wins). `client.test(name, function)` and `client.assert(condition, message)`; `client.log(…)` (and `console.log`); `client.exit()` ends the script.
- **`response`** (handlers): `status`; `body`: parsed JSON for a JSON response, a DOM document for XML, a stream for Server-Sent Events and NDJSON (`response.body.onEachLine((item, unsubscribe) => …, onFinish)`), else text; `headers.valueOf(name)`, `headers.valuesOf(name)`; `contentType.mimeType`, `contentType.charset`; `cookies()`, `cookiesByName(name)`.
- **`request`:** `method`; `url`, `body` and each of `headers.all` / `headers.findByName(name)` as written (`getRaw()`, `getRawValue()`) and with the variables known filled in (`tryGetSubstituted()`, `tryGetSubstitutedValue()`, or `request.url()` in a handler); `environment.get(name)`; `variables.set(name, value)` and `get(name)`: the request's own variables (a pre-request script's); `iteration()` and `templateValue(i)` when a request is sent once per element of a collection.
- **`jsonPath(object, "$.path")`** and **`xpath(xml, "//path")`**; **`DOMParser`** for XML and HTML; **`URLSearchParams`**; **`btoa`** and **`atob`**.
- **`crypto`:** hashes and HMAC (`crypto.sha256().updateWithText("…").digest().toHex()`, `crypto.hmac.sha256().withTextSecret(secret)…`, MD5, SHA-1, SHA-2 and SHA-3), `crypto.subtle` (RSA-OAEP, RSASSA-PKCS1-v1_5, RSA-PSS and ECDSA keys: generate, import and export as PKCS #8, SPKI or JWK, sign, verify, encrypt, decrypt; its answers come at once, not as promises), `crypto.getRandomValues`, `crypto.randomUUID`. **`jwt.sign`**, **`jwt.verify`** and **`jwt.decode`** (HS, RS, PS and ES algorithms).
- **Modules:** `import { f } from "./lib"` in a script loads `lib.js` from beside the request file (or anywhere in the project). A `={% import … %}` block at the top of the file makes its imports usable by every script in the file.

**Variables in order:** a name the environment defines wins, then scripts' globals, then the file's `@name =` variables, then the request's own.

**Collections:** when a request uses a variable whose value is a list (an environment's array, or `request.variables.set("id", [1, 2, 3])`), it's sent once for each element.

**What shows:** a script's logs and errors (with their line) show in the Run window under the response; tests show in a tree beside it, a node per request, failed ones with their message. Double-click a test to go to its `client.test` line.

**Limits:** a script runs apart from OxIDE and from your computer: no files (but the modules it imports), network, processes or timers; at most 10 seconds and 256 MB. A script past them is stopped and the run says so. IntelliJ's shell commands (`exec`, `spawn`) aren't there, and a WebSocket request's messages aren't handed to scripts (`onEachMessage`). In [Safe Mode](doc:project-security#safe-mode) nothing runs, scripts included.

## The response history

Every response (unless the request says `# @no-log`) is kept, outside the project, in OxIDE's data folder for the project: a file per response named `2024-03-01T101010.200.json` (date, time, status and type) and `http-requests-log.http`, the last 50 requests with their responses, newest first. The toolbar's **Open Log** opens it.

In a scratch file, each run adds a `<> file` line under its request, newest first, as IntelliJ does. Go to Declaration on one opens the response; the gutter's compare icon beside one compares it with the response before it.

## Environments and variables

- **In-place variables:** `@name = value` lines in the file, usable below them as `{{=name}}`.
- **Globals:** what scripts set with `client.global.set`, kept until OxIDE quits (see [Scripts](#scripts)).
- **Environments:** `http-client.env.json` beside the request file (or in a folder above it, up to the project's root; the nearest wins) defines named environments of variables; environments defined elsewhere in the project are offered too, so a scratch file can use the project's. `http-client.private.env.json` beside it holds secrets (keep it out of version control) and wins over it. A `$shared` environment's variables are in every environment.

  ```json
  {
    "dev": { "host": "http://localhost:8080" },
    "prod": { "host": "https://api.example.org" }
  }
  ```

- **Choosing one:** the toolbar at the top of each request file's editor (each editor of a split has its own) has **Run with:**, listing No Environment and the environments the files define, kept up to date as you edit them; the choice is kept for each file and project. The toolbar's **Environments** and **Private** open the two files (made from a template when missing).
- **Dynamic variables:** `{{=$uuid}}` (or `$random.uuid`), `{{=$timestamp}}`, `{{=$isoTimestamp}}`, `{{=$randomInt}}`, `{{=$random.integer(1, 10)}}`, `{{=$random.float(0, 1)}}`, `{{=$random.alphabetic(8)}}`, `{{=$random.alphanumeric(8)}}`, `{{=$random.hexadecimal(8)}}`, `{{=$random.email}}`, and the system's environment: `{{=$env.HOME}}` (or `$processEnv.HOME`). `{{=$projectRoot}}` and `{{=$historyFolder}}` are the project's folder and its history's.
- A request with a variable nothing defines isn't sent: the run says which.

## OAuth 2.0

An environment can say how to sign in to an API with OAuth 2.0, and requests then use the token it gets: `{{=$auth.token("my-api")}}` is the access token, `{{=$auth.idToken("my-api")}}` the ID token (OpenID Connect).

```json
{
  "dev": {
    "Security": {
      "Auth": {
        "my-api": {
          "Type": "OAuth2",
          "Grant Type": "Authorization Code",
          "Auth URL": "https://auth.example.org/authorize",
          "Token URL": "https://auth.example.org/token",
          "Redirect URL": "http://localhost:8765/callback",
          "Client ID": "my-client",
          "Scope": "openid profile",
          "PKCE": true
        }
      }
    }
  }
}
```

```http
GET https://api.example.org/me
Authorization: Bearer {{=$auth.token("my-api")}}
```

- **Grant Type:** `Authorization Code` (the default), `Implicit`, `Client Credentials`, `Password` (with `Username` and `Password`) or `Device Authorization` (with `Device Auth URL`).
- **Signing in in the browser** (Authorization Code and Implicit): OxIDE opens your browser at the `Auth URL` and waits, up to 5 minutes, for the answer on the `Redirect URL`, which must be on your computer (`http://localhost:<port>/…` or `http://127.0.0.1:<port>/…`) and registered with the service. With no `Redirect URL`, a free port's `/callback` is used. Stop ends the wait. **Device Authorization** shows a code in the Run window and opens the page to enter it on.
- **PKCE:** `true` (SHA-256), or `{"Code Challenge Method": "Plain", "Code Verifier": "…"}`.
- **The client's credentials:** `Client ID` and `Client Secret` (put the secret in `http-client.private.env.json`, under the same names: its `Security` joins the public file's), sent as `Authorization: Basic` unless `"Client Credentials"` says `"in body"` or `"none"`.
- **Custom Request Parameters** and **Custom Request Headers:** objects of names and values (a value may be a list, or `{"Value": "…", "Use": "In Auth Request"}` or `"In Token Request"`; else everywhere). `"Use ID Token": true` makes `$auth.token` give the ID token.
- Values may use variables (`"Client Secret": "{{=secret}}"`), and completion inside double braces offers each configuration's `$auth.token` and `$auth.idToken`.

A token is acquired when a request first needs it and kept, for the project and environment, until OxIDE quits; one that has expired is refreshed with its refresh token if it came with one, else acquired again. Changing the configuration acquires a new one. {{action:http.forgetOAuthTokens}} forgets them all (a token the service has revoked). Tokens are never written to disk; Copy as cURL uses a token already kept, and never signs in.

## cURL

- **Paste a cURL command** into a request file and it becomes a request, the command kept above it as a comment. **Paste as Plain Text** pastes it as it is.
- {{action:http.convertFromCurl}} (the toolbar's **Convert cURL**) asks for a command (the clipboard's, if it holds one) and adds its request.
- {{action:http.copyAsCurl}} puts the request at the caret on the clipboard as a cURL command, its variables filled in from the chosen environment.

## Endpoints

When a language finds the project's web endpoints (Rust's Axum routes, for example; they're listed in the [Endpoints](doc:tool-windows#endpoints) tool window), and for the project's **OpenAPI specifications** (files named `openapi.yaml`, `swagger.json`, `*.openapi.yml` and the like, OpenAPI 3 or Swagger 2: their paths, operations, query parameters and server address, under **OpenAPI** in the Endpoints window, Go to Declaration going to the path in the specification):

- **Completion** of a request's URL offers the endpoints' paths, this request's method's first. With nothing before the path yet, the address the app listens on is added (`http://localhost:3000/todos`); after a host or `{{=host}}` only the path. After `?`, the handler's query parameters that aren't in the URL yet.
- **Go to Declaration** ({{action:editor.gotoDeclaration}}) on a request's URL goes to its endpoint's handler: `/todos/42` matches `/todos/{id}`.
- In the Endpoints window's menu, **Generate Request in HTTP Client** adds a request for the endpoint to the `generated-requests.http` scratch file, and **Find Usages in Requests** lists the requests to it in the project's request files.

## Running requests from the command line

`oxide http` runs request files without a window, as the editor runs them: environments, variables, scripts and their tests, OAuth 2.0, cookies and all. Use it in scripts and continuous integration, as IntelliJ's HTTP Client CLI is used.

```sh
oxide http --env dev --report api/requests.http api/admin.http
```

- `-e`/`--env NAME`: the environment, from the environment files beside the request file (or above it, up to its project). `--env-file FILE` and `--private-env-file FILE` read these instead.
- `-V`/`--env-variables NAME=VALUE` and `-P`/`--private-env-variables NAME=VALUE`: variables over the environment's (repeat them).
- `-L`/`--log-level BASIC`: a line per request (its request line and response code) and the tests' results; `VERBOSE`, the default, shows everything the Run window would.
- `-r`/`--report [DIR]`: a JUnit XML report (`DIR/report.xml`, `reports` by default) with each test, for CI to show.
- `-D`/`--docker-mode`: `localhost` and `127.0.0.1` become `host.docker.internal` (OxIDE run in a container, the API on the machine).
- `--insecure`: no check of servers' certificates. `--connect-timeout` and `--socket-timeout` (seconds) unless a request sets its own.

Responses aren't kept in the history, and nothing about the run is remembered. The exit status is 0 when every request was sent and every test passed, 1 otherwise, and 2 when the command line is wrong.

## HTTP scratch files

{{action:ide.newScratchFile}} ▸ **HTTP Request** makes a request file among your scratch files, outside any project (see [Scratch files](doc:project-view#scratch-files)). It runs as any request file does, with the open project's environments.
