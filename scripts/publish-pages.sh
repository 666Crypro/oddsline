#!/usr/bin/env bash
# Builds app/ and publishes app/dist to the gh-pages branch (GitHub Pages, no Actions needed).
set -euo pipefail
cd "$(dirname "$0")/.."
(cd app && BASE_PATH=/oddsline/ npm run build)
tmp=$(mktemp -d)
cp -r app/dist/. "$tmp/"
touch "$tmp/.nojekyll"
cp "$tmp/index.html" "$tmp/404.html"
cd "$tmp"
git init -q -b gh-pages
git add -A
git -c user.name="666Crypro" -c user.email="666Crypro@users.noreply.github.com" commit -qm "Publish web app"
if git ls-files | grep -Ei 'secret|id.json|keypair|\.env'; then echo "refusing: secret-like file"; exit 1; fi
git push -f "https://github.com/666Crypro/oddsline.git" gh-pages
rm -rf "$tmp"
