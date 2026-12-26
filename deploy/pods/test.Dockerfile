# The test half of deploy/pods/two-copies.sh, for a computer that isn't Linux itself.
FROM rust:1-bookworm
WORKDIR /src
COPY . .
RUN cargo build --locked -p extend-service --example pod_test
ENTRYPOINT ["/src/target/debug/examples/pod_test"]
