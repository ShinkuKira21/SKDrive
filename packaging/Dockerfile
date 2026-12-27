# Where releases are built. Debian 12 is the oldest system they run on.
FROM rust:1.100.1-slim-bookworm
RUN apt-get update && apt-get install -y --no-install-recommends dpkg-dev libwebkit2gtk-4.1-dev zip && rm -rf /var/lib/apt/lists/*
