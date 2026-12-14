# Baseline implementations

Public reference implementations used for comparison.

## RealWorld ("Conduit") API

- https://github.com/gothinkster/realworld - specification and frontends
- https://github.com/lujakob/nestjs-realworld-example-app - TypeScript
- https://github.com/TonyMckes/conduit-realworld-example-app - Elixir/Phoenix
- https://github.com/gothinkster/golang-gin-realworld-example-app - Go/Gin
- https://github.com/TonyMckes/realworld-axum-sqlx - Rust/Axum

## RESP parsing

- https://github.com/redis/redis - reference RESP implementation (C)
- https://github.com/redis/redis-py - Python client parser
- https://github.com/NodeRedis/node-redis - Node.js parser
- https://github.com/mediocregopher/radix - Go parser

## Method

Each baseline is run on the same machine with the same workload; numbers are
recorded in `benchmarks/results/` together with the hardware and tool versions.
