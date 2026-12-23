#!/bin/sh
# Fetches and builds the original Bruno CLI in reference/bruno, at the commit this port was made
# from. Only needed to record behaviour again, never to build or test the Rust code.
set -eu
commit=85b41182fa24011e9c24a6c74e7c2aafcc0b0cd3
cd "$(dirname "$0")/.."
mkdir -p reference/bruno
cd reference/bruno
git init -q
git fetch -q --depth 1 https://github.com/usebruno/bruno "$commit"
git checkout -q FETCH_HEAD
npm ci --legacy-peer-deps --ignore-scripts --no-audit --no-fund
for package in bruno-query bruno-common bruno-converters bruno-requests schema-types bruno-filestore bruno-io; do
  npm run "build:$package"
done
npm run sandbox:bundle-libraries --workspace=packages/bruno-js
