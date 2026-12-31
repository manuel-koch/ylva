# Copyright © 2026 Manuel Koch
#
# Licensed under the Apache License, Version 2.0 (the "License");
# you may not use this file except in compliance with the License.
# You may obtain a copy of the License at
#
#     http://www.apache.org/licenses/LICENSE-2.0
#
# Unless required by applicable law or agreed to in writing, software
# distributed under the License is distributed on an "AS IS" BASIS,
# WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
# See the License for the specific language governing permissions and
# limitations under the License.

# Local-only image. Multi-platform digest pinning.
FROM rust:1-bookworm@sha256:2c873f08f668851095c2df73442a1a3097ba696d5a3ad46b05b52b69cf6b2e19 AS builder
WORKDIR /build

# .git is deliberately excluded by .dockerignore, so build.rs reports
# "Commit: unknown" rather than embedding host repository provenance.
COPY Cargo.toml Cargo.lock build.rs ./
COPY src ./src
COPY tests ./tests
RUN cargo build --release --locked

FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c
RUN apt-get update \
    && apt-get install --yes --no-install-recommends \
        bash \
        ca-certificates \
        git \
        python3 \
        zsh \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system ylva \
    && useradd --system --gid ylva --create-home --home-dir /home/ylva --shell /bin/bash ylva \
    && mkdir -p /workspace /home/ylva/.ylva \
    && chown -R ylva:ylva /workspace /home/ylva

COPY --from=builder --chown=ylva:ylva /build/target/release/ylva /usr/local/bin/ylva

ENV YLVA_HOME=/home/ylva/.ylva
WORKDIR /workspace
VOLUME ["/home/ylva/.ylva"]
USER ylva
ENTRYPOINT ["ylva"]
