# The Silicon Extend service in a pod (deploy/pod.yaml): the backend only, the website runs on Vercel.
FROM rust:1-bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p extend-service --bin extend-service && install -D target/release/extend-service /out/server

FROM gcr.io/distroless/cc-debian12:nonroot
COPY --from=build /out/server /server
COPY LICENSE THIRD_PARTY_NOTICES.md THIRD_PARTY_LICENSES.txt /usr/share/doc/silicon-extend/
# Production unless someone explicitly asks otherwise: it refuses the local stand-ins and needs its secrets.
ENV EXTEND_ENVIRONMENT=production \
    EXTEND_BIND=0.0.0.0:8080 \
    EXTEND_LOG_FORMAT=json
EXPOSE 8080
ENTRYPOINT ["/server"]
