# The Silicon Extend service in a pod (deploy/pod.yaml): the backend only, the website runs on Vercel.
# The two Debian versions go together: a program built on 13 does not start on 12.
FROM rust:1-trixie AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p extend-service --bin extend-service && install -D target/release/extend-service /out/server

FROM gcr.io/distroless/cc-debian13:nonroot
COPY --from=build /out/server /server
COPY LICENSE THIRD_PARTY_NOTICES.md THIRD_PARTY_LICENSES.txt /usr/share/doc/silicon-extend/
# Production unless someone explicitly asks otherwise: it refuses the local stand-ins and needs its secrets.
# It stops within 25 s (20 for commands, 5 for the timed work) because it runs as one copy, and the next one waits for it (deploy/pods/README.md).
ENV EXTEND_ENVIRONMENT=production \
    EXTEND_BIND=0.0.0.0:8080 \
    EXTEND_LOG_FORMAT=json \
    EXTEND_STOP_LIMIT_S=20
EXPOSE 8080
ENTRYPOINT ["/server"]
