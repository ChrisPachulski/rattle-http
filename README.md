<h1 align="center">rattle_http</h1>

<p align="center">
  <em>The names of axum, with no tokio, hyper or serde underneath.</em>
</p>

<p align="center">
  <img src="https://img.shields.io/badge/license-MIT%20AND%20BSD--3--Clause-111111?style=flat-square" alt="License: MIT AND BSD-3-Clause">
  <img src="https://img.shields.io/badge/dependencies-siblings%20only-111111?style=flat-square" alt="Dependencies: siblings only">
  <img src="https://img.shields.io/badge/routing%20decisions-proved-111111?style=flat-square" alt="Routing decisions: proved">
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
- **Compared with the original**, answer by answer, against axum 0.8.9 on hyper 1.13.1.
- **Proved decisions**: which route and which handler a request gets, and whether its connection goes on.

## Quick start

It is for x86-64 Linux, like [Rattle](https://github.com/anthropics/rattle) itself. In `MODULE.bazel`:

```starlark
bazel_dep(name = "rattle")
local_path_override(module_name = "rattle", path = "/path/to/rattle/rattle")

bazel_dep(name = "rattle_http")
[
    git_override(
        module_name = "rattle_" + name,
        remote = "https://github.com/ChrisPachulski/rattle-" + name + ".git",
        branch = "main",  # or pin each: commit = "..."
    )
    for name in ["http", "futures", "httpcore", "json", "os", "rt"]
]
```

and in `BUILD.bazel`, `"@rattle_http//:rattle_http"` among the `deps`. The list names the libraries below this one
too, since Bazel reads overrides only from the module that you build. `rattle` is the `rattle/` folder of a checkout of Rattle whose compiler
is built.

With cargo, clone those six repositories into one folder: `rattle_http = { path = "../rattle-http" }`.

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

## Proof status

What decides is apart from what waits. `rules/` is a crate of its own with the decisions that need no socket. `bazel build
//rules:rattle_http_rules` proves it, with no axiom and nothing left out, with Rattle at commit `3237c1496`. All of it has no undefined
behaviour, as far as Rattle's own assumptions hold (see its docs). Its contracts, in terms of `rules/specs/`:

| | What is proved |
|---|---|
| `Table::find` | The route it gives has the path, and the values are the path's texts for its parameters and wildcard. Of any other route in the table that has the path, it is the one preferred: where the two begin to differ, text goes before a parameter and a parameter before a wildcard. `None` only if no route has the path. It never panics. |
| `Table::insert` | A route goes in if none is in its way, and the others stay. Otherwise the table stays as it was, and the error names one that is: the same pieces, or a parameter where the other has a wildcard. |
| `choose` | The method's own handler, `GET`'s for a `HEAD` that has none, and otherwise the fallback, which is the `405`. It never panics. |
| `persistence` | Whether the connection goes on after a response, and what is added to its `connection` header. It follows (`proofs/Told.antt`) that a client of HTTP/1.1 reads `close` whenever the connection ends, unless the status is 101, and that one of HTTP/1.0 reads `keep-alive` whenever it goes on. It never panics. |
| `starts_http2` | True exactly if the input is HTTP/2's whole preface, after any line breaks. It never panics. |

Not proved:

- The rest of the crate, which is built with `proved = False`: Rattle refuses a proved crate whose dependencies aren't, and
  `rattle_futures` and `rattle_rt`, which calls libc, aren't.
- So also what calls `rules/`: how a route's text is read into pieces and names (`routing/matcher.rs`), that names and values are put
  together in order, the words of a refused route, the text of `allow`, that the flags given to `persistence` are what the headers say, and that
  a connection does what the answer says.
- That calls end, and that `insert` doesn't panic.

The tests cover those. Cargo builds `rules/src/plain/`, a copy of the `.rt` files without the contracts, and a test in `oracle/` compares the two.

Of 16 bugs planted in `rules/`, such as a wildcard before a parameter, a `/` that doesn't end a value, or a 101 that says `close`, the
proof refused 15, three of them because a fact that it names was gone with the changed code. The one that it let through makes a search never
end, which the oracle notices. The oracle found 9 of 9 bugs planted in the code around `rules/`.

## Tests

```sh
bazel test //:rattle_http_test     # the unit tests, built by Rattle
cargo test                         # the same, built by rustc
(cd oracle && cargo test --workspace --release)  # against axum
```

| | Passed |
|---|---|
| Unit tests, Rattle | 16 of 16 |
| Unit tests, rustc | 16 of 16, and 1 doctest |
| Oracle | 26 of 26 tests, run with `ORACLE_SCALE=2`, against axum 0.8.9 on hyper 1.13.1, hyper-util 0.1.23, http 1.6.0 and tokio 1.55.1 |

Among what has to be the same as axum's in the oracle, byte for byte apart from the date:

- the answers to 60,000 generated pipelines of requests and to 120,000 damaged requests, in pieces that arrive one after the other,
- those to 191 texts that are, contain or resemble HTTP/2's preface, cut at every place, and for some at every two places (13,820 connections),
- what 640 combinations of `connection` headers, status and version do to a connection,
- 40,000 generated tables of routes: the same ones refused, and the same routes for 323,800 paths.

Three of the tests talk to a server program over sockets. They also pass with that program compiled by Rattle:
`bazel build //oracle:oracle_http_server`, then `cd oracle && SERVER=/path/to/it cargo test -p oracle_http_server`.

Run with Rattle at commit `3237c1496`, Bazel 9.3.1 and rustc 1.96.1. Over loopback this library answered requests faster than axum in each of the
five measured cases, but it finds a route 1.3 to 3.8 times slower than matchit: [bench/RESULTS.md](bench/RESULTS.md).

## Limits

- No HTTP/2, TLS, WebSockets, multipart, server-sent events, `ConnectInfo`, `MatchedPath` or `OriginalUri`, and no
  macros.
- Of tower and tower-http, only what is named above and `Service`, `Layer`, `ServiceBuilder`, `ServiceExt::oneshot`,
  `ready`, `service_fn`, `layer_fn` and `option_layer`.
- It follows hyper 1.13.1 and hyper-util 0.1.23. Other versions of hyper answer some requests differently, so the comparison pins these.
- On purpose unlike hyper: it waits for a slow client to take the end of a response before it closes the connection.
- x86-64 Linux is the only platform that was tested.

## Credits

The names, signatures, texts and behaviour are those of axum, tower and tower-http by their contributors and of hyper by
Sean McArthur, and short parts are close to their source. The route matching has the rules of matchit by Ibraheem Ahmed,
which is based on Julien Schmidt's httprouter (BSD 3-Clause). The table of media types is mime_guess's, by Austin
Bonander. All notices are in `NOTICE`. The rest is under the MIT License in `LICENSE`.
