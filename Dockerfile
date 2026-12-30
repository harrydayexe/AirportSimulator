# The web app, built from source and served by nginx on port 8080. Everything runs in the visitor's
# browser, so the image holds only static files. `just docker` builds and runs it. It has only the
# airport page: for the runway timeline, replica view and debug page too, build with
# `--build-arg WEB_BUILD=web-build`.

# Must match "packageManager" in web/package.json.
FROM oven/bun:1.4.4-slim AS bun

# Must match rust-toolchain.toml, or rustup downloads that version as well.
FROM rust:1.97.0 AS build
ARG JUST_VERSION=1.60.0
SHELL ["bash", "-euo", "pipefail", "-c"]
WORKDIR /src
COPY --from=bun /usr/local/bin/bun /usr/local/bin/bun

# The tools, in layers that change only when their versions do.
RUN curl -fsSL "https://github.com/casey/just/releases/download/$JUST_VERSION/just-$JUST_VERSION-$(uname -m)-unknown-linux-musl.tar.gz" \
    | tar -xz -C /usr/local/bin just
COPY rust-toolchain.toml ./
RUN rustup toolchain install
COPY justfile ./
RUN version="$(just --evaluate wasm_bindgen_version)"; \
    name="wasm-bindgen-$version-$(uname -m)-unknown-linux-musl"; \
    curl -fsSL "https://github.com/wasm-bindgen/wasm-bindgen/releases/download/$version/$name.tar.gz" \
    | tar -xz -C /usr/local/bin --strip-components=1 "$name/wasm-bindgen"
COPY web/package.json web/bun.lock web/
RUN cd web && bun install --frozen-lockfile

COPY . .
ARG WEB_BUILD=web-build-demo
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    just "$WEB_BUILD"
# Compressed copies beside the originals, for nginx's gzip_static.
RUN gzip -9 --keep web/dist/*

FROM nginxinc/nginx-unprivileged:stable-alpine
COPY deploy/nginx.conf /etc/nginx/conf.d/default.conf
COPY --from=build /src/web/dist/ /usr/share/nginx/html/
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=3s --start-period=5s \
    CMD wget -q -O /dev/null http://127.0.0.1:8080/ || exit 1
