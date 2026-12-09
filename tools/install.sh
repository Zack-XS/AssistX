#!/bin/sh
# First-time setup: builds the server, starts it once to make data/owner.token, stops it, prints the token.
# Does not install a service. Usage: tools/install.sh   (then: cd server && cargo run -j1)
set -e
cd "$(dirname "$0")/../server"
command -v cargo >/dev/null 2>&1 || { echo "Install Rust first: https://rustup.rs" >&2; exit 1; }
cargo build -j1
PORT=${AGENT_PORT:-8787}
if [ ! -f data/owner.token ]; then
  AGENT_PORT=$PORT cargo run -j1 -q >/dev/null 2>&1 &
  PID=$!
  trap 'kill $PID 2>/dev/null' EXIT
  for _ in $(seq 1 60); do [ -f data/owner.token ] && break; sleep 1; done
fi
[ -f data/owner.token ] || { echo "No token was made. Run: cd server && cargo run -j1" >&2; exit 1; }
echo "Your owner token (keep it private): $(cat data/owner.token)"
echo "Start the server: cd server && cargo run -j1"
echo "Next: docs/getting-started/first-10-minutes.md"
