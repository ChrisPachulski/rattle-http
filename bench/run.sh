#!/bin/bash
# Builds the programs and times them. Run it on x86-64 Linux, in this folder:
#   RATTLE=/path/to/rattle/rattle OUT=/some/folder ./run.sh build
#   OUT=/some/folder ./run.sh measure > raw.txt
set -eu
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$OUT"
if [ "$1" = build ]; then
    (cd "$here/.." && bazel --output_base="${BASE:-$OUT/bazel-http}" build --override_module=rattle="$RATTLE" ${DISK:+--disk_cache=$DISK} //bench:bench_http //bench:bench_routes)
    install -m 755 "$here/../bazel-bin/bench/bench_http" "$OUT/http-ours-rattle"
    install -m 755 "$here/../bazel-bin/bench/bench_routes" "$OUT/routes-ours-rattle"
    export CARGO_TARGET_DIR=$OUT/cargo
    (cd "$here" && cargo build --release)
    install -m 755 "$CARGO_TARGET_DIR/release/bench_http" "$OUT/http-ours-rustc"
    install -m 755 "$CARGO_TARGET_DIR/release/bench_routes" "$OUT/routes-ours-rustc"
    (cd "$here/../oracle" && cargo build --release --example axum_speed --example matchit_speed)
    install -m 755 "$CARGO_TARGET_DIR/release/examples/axum_speed" "$OUT/http-original-rustc"
    install -m 755 "$CARGO_TARGET_DIR/release/examples/matchit_speed" "$OUT/routes-original-rustc"
    exit
fi
for run in 1 2 3 4 5 6 7; do
    for what in routes http; do
        for program in original-rustc ours-rustc ours-rattle; do
            "$OUT/$what-$program" | sed "s/^/$run $program /"
        done
    done
done
