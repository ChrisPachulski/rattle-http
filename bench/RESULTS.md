# How fast requests are answered and routes are found

Measured on January 1 2027 at 10:05 AM PST, on an Intel Core i9-10910 in a Linux container (Docker on a Mac). The run held the lock that other
builds and tests take, but the load average was still 4.8 at its start and end. The raw numbers show the spread.

- **ours, rustc** and **ours, Rattle** are this library, built by `cargo build --release` (rustc 1.96.1) and by Rattle's O3 (commit
  `3237c1496`).
- **axum** is axum 0.8.9 on hyper 1.13.1 and tokio 1.55.1, and **matchit** is matchit 0.8.4, which axum uses. Both are built by rustc.

Each number is the median of 7 runs. Lower is better.

## Requests over loopback

Microseconds for a request, with 64 connections that are kept open, 4 client threads and 4 server threads on the same machine. So the clients'
time is in it too, and our programs use clients built by the same compiler as the server.

| What | axum | ours, rustc | ours, Rattle |
|---|---|---|---|
| text | 6.18 | 4.78 | 4.82 |
| json_echo | 7.76 | 7.06 | 6.83 |
| path_and_query | 6.87 | 5.64 | 5.34 |
| stream_1_mib | 205.6 | 152.6 | 202.8 |
| stream_1_mib_server | 233.9 | 126.6 | 144.5 |

`text` is a short answer, `json_echo` reads and writes a JSON object, `path_and_query` has two parameters and a query, and `stream_1_mib` is a
body of 64 pieces. `stream_1_mib_server` is the same with a client that costs the same under both compilers.

Ours had the lower median in every row. The least and greatest of the 7 overlap in `json_echo`, in `path_and_query` and `stream_1_mib` with rustc,
and in `stream_1_mib` with Rattle, so there the order isn't certain.

## Finding a route

Nanoseconds for a lookup, without a server: 5 routes and 6 paths, and 134 routes and 98 paths.

| What | matchit | ours, rustc | ours, Rattle |
|---|---|---|---|
| routes_5 | 32 | 44 | 41 |
| routes_134 | 68 | 152 | 255 |

Ours loses both: 1.4 and 2.2 times matchit's time with rustc, and 1.3 and 3.8 times with Rattle. matchit compares whole pieces of text in a tree, and
ours looks at one letter after the other in a sorted list, which is what made the proof short.

No other Rattle library was compared.

```sh
RATTLE=/path/to/rattle/rattle OUT=/some/folder ./run.sh build
OUT=/some/folder ./run.sh measure
```

## Raw numbers

Run, program, what, requests or lookups, nanoseconds in all, and a checksum of every answer, which is the same for all programs.

```text
1 original-rustc routes_5 2400000 70400664 8d15cfd32a623480
1 original-rustc routes_134 2399922 162928058 98b941820a1104a2
1 ours-rustc routes_5 2400000 108366492 8d15cfd32a623480
1 ours-rustc routes_134 2399922 357017355 98b941820a1104a2
1 ours-rattle routes_5 2400000 97630228 8d15cfd32a623480
1 ours-rattle routes_134 2399922 625624350 98b941820a1104a2
1 original-rustc text 256000 1468666355 2f8eed4632ff2c44
1 original-rustc json_echo 128000 928951049 03913a99d4ce91aa
1 original-rustc path_and_query 128000 870712629 a0ecfc77b84a12b4
1 original-rustc stream_1_mib 1920 394966335 8273facbea0e72e2
1 original-rustc stream_1_mib_server 1920 449088814 8273facbea0e72e2
1 ours-rustc text 256000 1060485910 2f8eed4632ff2c44
1 ours-rustc json_echo 128000 850433336 03913a99d4ce91aa
1 ours-rustc path_and_query 128000 683292681 a0ecfc77b84a12b4
1 ours-rustc stream_1_mib 1920 262848232 8273facbea0e72e2
1 ours-rustc stream_1_mib_server 1920 281024527 8273facbea0e72e2
1 ours-rattle text 256000 1372235281 2f8eed4632ff2c44
1 ours-rattle json_echo 128000 802874807 03913a99d4ce91aa
1 ours-rattle path_and_query 128000 615686667 a0ecfc77b84a12b4
1 ours-rattle stream_1_mib 1920 346288794 8273facbea0e72e2
1 ours-rattle stream_1_mib_server 1920 286032954 8273facbea0e72e2
2 original-rustc routes_5 2400000 76737267 8d15cfd32a623480
2 original-rustc routes_134 2399922 154258968 98b941820a1104a2
2 ours-rustc routes_5 2400000 109010218 8d15cfd32a623480
2 ours-rustc routes_134 2399922 363791926 98b941820a1104a2
2 ours-rattle routes_5 2400000 92246016 8d15cfd32a623480
2 ours-rattle routes_134 2399922 615107808 98b941820a1104a2
2 original-rustc text 256000 1610080508 2f8eed4632ff2c44
2 original-rustc json_echo 128000 1028360657 03913a99d4ce91aa
2 original-rustc path_and_query 128000 903915364 a0ecfc77b84a12b4
2 original-rustc stream_1_mib 1920 412236169 8273facbea0e72e2
2 original-rustc stream_1_mib_server 1920 455694180 8273facbea0e72e2
2 ours-rustc text 256000 1198582391 2f8eed4632ff2c44
2 ours-rustc json_echo 128000 976641560 03913a99d4ce91aa
2 ours-rustc path_and_query 128000 1104553020 a0ecfc77b84a12b4
2 ours-rustc stream_1_mib 1920 762374843 8273facbea0e72e2
2 ours-rustc stream_1_mib_server 1920 328959160 8273facbea0e72e2
2 ours-rattle text 256000 1215797002 2f8eed4632ff2c44
2 ours-rattle json_echo 128000 771903695 03913a99d4ce91aa
2 ours-rattle path_and_query 128000 643310714 a0ecfc77b84a12b4
2 ours-rattle stream_1_mib 1920 382274327 8273facbea0e72e2
2 ours-rattle stream_1_mib_server 1920 300413515 8273facbea0e72e2
3 original-rustc routes_5 2400000 78741223 8d15cfd32a623480
3 original-rustc routes_134 2399922 157567543 98b941820a1104a2
3 ours-rustc routes_5 2400000 104924214 8d15cfd32a623480
3 ours-rustc routes_134 2399922 348460529 98b941820a1104a2
3 ours-rattle routes_5 2400000 91968425 8d15cfd32a623480
3 ours-rattle routes_134 2399922 611300972 98b941820a1104a2
3 original-rustc text 256000 1647707446 2f8eed4632ff2c44
3 original-rustc json_echo 128000 1060520446 03913a99d4ce91aa
3 original-rustc path_and_query 128000 879179990 a0ecfc77b84a12b4
3 original-rustc stream_1_mib 1920 341164189 8273facbea0e72e2
3 original-rustc stream_1_mib_server 1920 371387184 8273facbea0e72e2
3 ours-rustc text 256000 1224793205 2f8eed4632ff2c44
3 ours-rustc json_echo 128000 952495012 03913a99d4ce91aa
3 ours-rustc path_and_query 128000 722131387 a0ecfc77b84a12b4
3 ours-rustc stream_1_mib 1920 292139096 8273facbea0e72e2
3 ours-rustc stream_1_mib_server 1920 241258953 8273facbea0e72e2
3 ours-rattle text 256000 1223870284 2f8eed4632ff2c44
3 ours-rattle json_echo 128000 916819791 03913a99d4ce91aa
3 ours-rattle path_and_query 128000 720258496 a0ecfc77b84a12b4
3 ours-rattle stream_1_mib 1920 400808295 8273facbea0e72e2
3 ours-rattle stream_1_mib_server 1920 276667479 8273facbea0e72e2
4 original-rustc routes_5 2400000 75490954 8d15cfd32a623480
4 original-rustc routes_134 2399922 164277245 98b941820a1104a2
4 ours-rustc routes_5 2400000 100345332 8d15cfd32a623480
4 ours-rustc routes_134 2399922 352426065 98b941820a1104a2
4 ours-rattle routes_5 2400000 107181097 8d15cfd32a623480
4 ours-rattle routes_134 2399922 602752773 98b941820a1104a2
4 original-rustc text 256000 1583474864 2f8eed4632ff2c44
4 original-rustc json_echo 128000 993060221 03913a99d4ce91aa
4 original-rustc path_and_query 128000 849904540 a0ecfc77b84a12b4
4 original-rustc stream_1_mib 1920 394754664 8273facbea0e72e2
4 original-rustc stream_1_mib_server 1920 448117220 8273facbea0e72e2
4 ours-rustc text 256000 1315781952 2f8eed4632ff2c44
4 ours-rustc json_echo 128000 888012522 03913a99d4ce91aa
4 ours-rustc path_and_query 128000 679730184 a0ecfc77b84a12b4
4 ours-rustc stream_1_mib 1920 306700287 8273facbea0e72e2
4 ours-rustc stream_1_mib_server 1920 226757956 8273facbea0e72e2
4 ours-rattle text 256000 1233679152 2f8eed4632ff2c44
4 ours-rattle json_echo 128000 908849061 03913a99d4ce91aa
4 ours-rattle path_and_query 128000 693491993 a0ecfc77b84a12b4
4 ours-rattle stream_1_mib 1920 344175470 8273facbea0e72e2
4 ours-rattle stream_1_mib_server 1920 263046438 8273facbea0e72e2
5 original-rustc routes_5 2400000 76887989 8d15cfd32a623480
5 original-rustc routes_134 2399922 163924060 98b941820a1104a2
5 ours-rustc routes_5 2400000 97327458 8d15cfd32a623480
5 ours-rustc routes_134 2399922 363674357 98b941820a1104a2
5 ours-rattle routes_5 2400000 93575950 8d15cfd32a623480
5 ours-rattle routes_134 2399922 599404781 98b941820a1104a2
5 original-rustc text 256000 1559657568 2f8eed4632ff2c44
5 original-rustc json_echo 128000 985130638 03913a99d4ce91aa
5 original-rustc path_and_query 128000 862935919 a0ecfc77b84a12b4
5 original-rustc stream_1_mib 1920 320558612 8273facbea0e72e2
5 original-rustc stream_1_mib_server 1920 460561177 8273facbea0e72e2
5 ours-rustc text 256000 1316714719 2f8eed4632ff2c44
5 ours-rustc json_echo 128000 903742163 03913a99d4ce91aa
5 ours-rustc path_and_query 128000 786347009 a0ecfc77b84a12b4
5 ours-rustc stream_1_mib 1920 293042008 8273facbea0e72e2
5 ours-rustc stream_1_mib_server 1920 243025299 8273facbea0e72e2
5 ours-rattle text 256000 1287189968 2f8eed4632ff2c44
5 ours-rattle json_echo 128000 934001352 03913a99d4ce91aa
5 ours-rattle path_and_query 128000 715778352 a0ecfc77b84a12b4
5 ours-rattle stream_1_mib 1920 400434632 8273facbea0e72e2
5 ours-rattle stream_1_mib_server 1920 264189879 8273facbea0e72e2
6 original-rustc routes_5 2400000 85143729 8d15cfd32a623480
6 original-rustc routes_134 2399922 183588545 98b941820a1104a2
6 ours-rustc routes_5 2400000 105058411 8d15cfd32a623480
6 ours-rustc routes_134 2399922 376574630 98b941820a1104a2
6 ours-rattle routes_5 2400000 103235365 8d15cfd32a623480
6 ours-rattle routes_134 2399922 627683009 98b941820a1104a2
6 original-rustc text 256000 1664504510 2f8eed4632ff2c44
6 original-rustc json_echo 128000 1070275432 03913a99d4ce91aa
6 original-rustc path_and_query 128000 925875704 a0ecfc77b84a12b4
6 original-rustc stream_1_mib 1920 411993281 8273facbea0e72e2
6 original-rustc stream_1_mib_server 1920 356692311 8273facbea0e72e2
6 ours-rustc text 256000 1223537859 2f8eed4632ff2c44
6 ours-rustc json_echo 128000 927962328 03913a99d4ce91aa
6 ours-rustc path_and_query 128000 719187443 a0ecfc77b84a12b4
6 ours-rustc stream_1_mib 1920 284510228 8273facbea0e72e2
6 ours-rustc stream_1_mib_server 1920 319910825 8273facbea0e72e2
6 ours-rattle text 256000 1367932988 2f8eed4632ff2c44
6 ours-rattle json_echo 128000 874166792 03913a99d4ce91aa
6 ours-rattle path_and_query 128000 683266244 a0ecfc77b84a12b4
6 ours-rattle stream_1_mib 1920 389319160 8273facbea0e72e2
6 ours-rattle stream_1_mib_server 1920 277425650 8273facbea0e72e2
7 original-rustc routes_5 2400000 74133271 8d15cfd32a623480
7 original-rustc routes_134 2399922 169847604 98b941820a1104a2
7 ours-rustc routes_5 2400000 102066877 8d15cfd32a623480
7 ours-rustc routes_134 2399922 379027350 98b941820a1104a2
7 ours-rattle routes_5 2400000 99303594 8d15cfd32a623480
7 ours-rattle routes_134 2399922 607854106 98b941820a1104a2
7 original-rustc text 256000 1506191467 2f8eed4632ff2c44
7 original-rustc json_echo 128000 971582076 03913a99d4ce91aa
7 original-rustc path_and_query 128000 900738625 a0ecfc77b84a12b4
7 original-rustc stream_1_mib 1920 388398189 8273facbea0e72e2
7 original-rustc stream_1_mib_server 1920 473114381 8273facbea0e72e2
7 ours-rustc text 256000 1203619425 2f8eed4632ff2c44
7 ours-rustc json_echo 128000 888514672 03913a99d4ce91aa
7 ours-rustc path_and_query 128000 748269650 a0ecfc77b84a12b4
7 ours-rustc stream_1_mib 1920 326450313 8273facbea0e72e2
7 ours-rustc stream_1_mib_server 1920 239633164 8273facbea0e72e2
7 ours-rattle text 256000 1224458193 2f8eed4632ff2c44
7 ours-rattle json_echo 128000 871732049 03913a99d4ce91aa
7 ours-rattle path_and_query 128000 683306587 a0ecfc77b84a12b4
7 ours-rattle stream_1_mib 1920 408003567 8273facbea0e72e2
7 ours-rattle stream_1_mib_server 1920 314416577 8273facbea0e72e2
```
