#!/bin/sh
# Builds the admin portal into dist/ in the layout the ecom kernel serves.
set -eu
cd "$(dirname "$0")"

if ! command -v trunk >/dev/null 2>&1; then
  cargo install --locked trunk --version 0.22.3
fi

mkdir -p styles/.generated
cargo run --quiet --locked > styles/.generated/tokens.css

trunk build --release --locked

out=target/trunk
rm -rf dist
mkdir -p dist/assets
cp "$out"/*.wasm "$out"/*.js "$out"/*.css dist/assets/
if [ -d "$out/snippets" ]; then
  cp -r "$out/snippets" dist/assets/snippets
fi

# The kernel's CSP blocks inline scripts, so startup moves to an external module.
sed -n '/<script type="module">/,/<\/script>/p' "$out/index.html" | sed '1d;$d' > dist/assets/boot.js
sed '/<script type="module">/,/<\/script>/d' "$out/index.html" \
  | sed 's#</head>#<script type="module" src="/admin/assets/boot.js"></script></head>#' > dist/index.html
