<h1 align="center">rattle_http</h1>

<p align="center">
  <em>The names of axum, with no tokio, hyper or serde underneath.</em>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/license-MIT%20AND%20BSD--3--Clause-111111?style=flat-square" alt="License: MIT AND BSD-3-Clause">
  <img src="https://img.shields.io/badge/dependencies-siblings%20only-111111?style=flat-square" alt="Dependencies: siblings only">
  <img src="https://img.shields.io/badge/Rattle%20build-not%20proved-111111?style=flat-square" alt="Rattle build: not proved">
</p>

You know this one: a `Router`, a function that takes a `Path` and gives a `String`, and `serve`. Here the whole stack below it,
down to the runtime, also compiles with Rattle.

`rattle_http` is an HTTP/1.1 server library for [Rattle](https://github.com/anthropics/rattle) and Rust, with the names and behaviour of
[axum](https://github.com/tokio-rs/axum) 0.8.9: routing, extractors, responses, middleware and `serve`. It also has parts
of tower 0.5 (`tower`) and of tower-http 0.7 (`tower_http`: CORS, timeouts, `ServeDir` and `ServeFile`). It depends only
on the sibling libraries below.

## Features

- **Routing** by path and method, with parameters, wildcards, nesting, merging and fallbacks.
- **Extractors and responses**: `Path`, `Query`, `State`, `Extension`, `Form`, `Json` and your own.
- **Middleware**: `from_fn`, `Layer` and `ServiceBuilder`, and from tower-http CORS, timeouts, `ServeDir` and `ServeFile`.
- **Graceful shutdown**: `serve(..).with_graceful_shutdown(signal)` answers the requests under way, and then ends.
- **Compared with the original**, answer by answer, against axum 0.8.9 on hyper 1.10.1.

## Quick start

With Bazel, in your `MODULE.bazel`:

```starlark
bazel_dep(name = "rattle")
local_path_override(module_name = "rattle", path = "/path/to/rattle/rattle")

bazel_dep(name = "rattle_http")
local_path_override(module_name = "rattle_http", path = "../rattle-http")
```

and `"@rattle_http//:rattle_http"` in the `deps` of your crate. `rattle` is the `rattle/` folder of a checkout of
[Rattle](https://github.com/anthropics/rattle) whose compiler is built; to build here, set its path in this repository's
`MODULE.bazel` too.

This crate needs `rattle-futures`, `rattle-httpcore`, `rattle-json`, `rattle-os`, `rattle-rt` checked out next to it.
The local paths are placeholders: once the owner has published these repositories, their URLs (`git_override`) replace
them. Bazel reads overrides from the root module only, so your `MODULE.bazel` needs one for each of them.

With cargo (Rust 2024 edition; tested with 1.96): `rattle_http = { path = "../rattle-http" }`.

The example names `rattle_rt` too, so it needs that as a dependency of its own: `"@rattle_rt//:rattle_rt"` in `deps`, or
`rattle_rt = { path = "../rattle-rt" }` with cargo.

```rust,no_run
use rattle_http::Router;
use rattle_http::extract::Path;
use rattle_http::routing::get;
use rattle_rt::net::TcpListener;

async fn hello(Path(name): Path<String>) -> String {
    format!("Hello, {name}!")
}

let runtime = rattle_rt::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
runtime.block_on(async {
    let app: Router = Router::new().route("/hello/{name}", get(hello));
    let listener = TcpListener::bind("127.0.0.1:3000").await.unwrap();
    rattle_http::serve(listener, app).await.unwrap();
});
```

Types that JSON, queries, forms and paths are read into implement `rattle_json`'s `FromJson` in place of serde's
`Deserialize`; its `json_type!` macro writes that.

## How it works

One task per connection reads requests, runs their handlers and writes the responses in order.

```mermaid
%%{init: {"flowchart": {"defaultRenderer": "elk"}} }%%
flowchart TD
    client[/"a client"/] --> serve["serve: Listener::accept"]
    serve -->|"a task of its own"| conn["Connection"]
    conn -->|"HeadReader of rattle_httpcore"| router{"Router: which path and method?"}
    router -->|"one it has"| route["the route, inside its layers"]
    router -->|"another"| fallback["the fallback, inside its layers"]
    route --> extract["extractors: Path, Query, State, Json"]
    fallback --> extract
    extract -->|"they take what they need"| handler["your handler"]
    extract -->|"a rejection"| into["IntoResponse"]
    handler --> into
    into -->|"encode_response"| sent(["the response, on the same connection"])
    class client source
    class serve,conn,route,fallback,extract,handler,into step
    class router choice
    class sent output
    classDef source fill:#2a4858,stroke:#00f0ff,color:#e0e0e0
    classDef step fill:#1a1a2a,stroke:#8888cc,color:#c0c0c0
    classDef choice fill:#3a3a1a,stroke:#ffcc00,color:#e0e0e0
    classDef output fill:#1a3a2a,stroke:#00ff88,color:#e0e0e0
```

## What was tested

- 16 unit tests, which pass under rustc (`cargo test`, with 1 doctest) and under Rattle
  (`bazel test //:rattle_http_test`).
- 23 tests in `oracle/` against axum 0.8.9 on hyper 1.10.1, all passing. Among what has to be the same:
  the answers to 60,000 generated requests and 40,000 generated bodies, 20,000 generated tables of routes, 30,000
  pipelines and 60,000 damaged requests byte for byte apart from the date, and 2,000 graceful shutdowns. Run them with
  `cd oracle && cargo test --workspace`.
- 3 of those 23 talk to a server program over sockets. They also pass with that program compiled by Rattle:
  `bazel build //oracle:oracle_http_server`, then
  `cd oracle && SERVER=/path/to/it cargo test -p oracle_http_server`.
- `bench/` prints the same 5 checksums when rustc and when Rattle compiled it. No speed is claimed here.

## Proof status

Not proved: the crate is built with `proved = False` and has no contracts. It can't be proved as it is, since Rattle
refuses a proved crate with unproved dependencies, and `rattle_futures` and `rattle_rt` (which calls libc)
aren't proved.

## Limits

- No HTTP/2, TLS, WebSockets, multipart, server-sent events, `ConnectInfo`, `MatchedPath` or `OriginalUri`, and no
  macros.
- Of tower and tower-http, only what is named above and `Service`, `Layer`, `ServiceBuilder`, `ServiceExt::oneshot`,
  `ready`, `service_fn`, `layer_fn` and `option_layer`.
- It follows hyper 1.10.1. Later versions of hyper answer some requests differently, so the comparison pins that one.
- On purpose unlike hyper: it waits for a slow client to take the end of a response before it closes the connection.
- x86-64 Linux is the only platform that was tested.

## Credits

The names, signatures, texts and behaviour are those of axum, tower and tower-http by their contributors and of hyper by
Sean McArthur, and short parts are close to their source. The route matching has the rules of matchit by Ibraheem Ahmed,
which is based on Julien Schmidt's httprouter (BSD 3-Clause). The table of media types is mime_guess's, by Austin
Bonander. All notices are in `NOTICE`. The rest is under the MIT License in `LICENSE`.
