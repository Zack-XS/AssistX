#!/bin/sh
# Runs the page tests in a throwaway copy on the AssistX server (not on this Mac). Usage: tools/server-page-test.sh <logfile>
set -e
cd "$(dirname "$0")/.."
H=assistantx-server; D=ui-premium-scratch
MAIN=$(cd ../.. && pwd)
T=$(mktemp -d)
# server/node is git-ignored: take it from the main tree (scratch copy only)
tar --exclude=target -cf "$T/src.tar" server android/app/src/main/assets/index.html 2>/dev/null
tar --exclude=target -cf "$T/node.tar" -C "$MAIN" server/node 2>/dev/null
scp -q "$T/src.tar" "$T/node.tar" "$H:/tmp/"
rm -rf "$T"
# keep the server's target/ folder between runs; replace the sources
ssh $H "mkdir -p $D && cd $D && rm -rf android && mkdir -p server && find server -mindepth 1 -maxdepth 1 ! -name target -exec rm -rf {} + && tar -xf /tmp/src.tar 2>/dev/null; tar -xf /tmp/node.tar 2>/dev/null; rm -f /tmp/src.tar /tmp/node.tar"
ssh $H "cd $D/server && . ~/.cargo/env && cargo test -j1 --test page 2>&1" | tee "$1"
