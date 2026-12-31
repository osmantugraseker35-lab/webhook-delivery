FROM rust:1-slim-trixie AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked

FROM debian:trixie-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --no-create-home kanca && install -d -o kanca /data
COPY --from=build /src/target/release/kanca /usr/local/bin/kanca
USER kanca
VOLUME /data
ENV KANCA_ADDR=0.0.0.0:8080 KANCA_DB=/data/kanca.db
EXPOSE 8080
CMD ["kanca"]
