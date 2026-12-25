#!/usr/bin/env bash
# Fails unless the code blocks on the published page (site-build.sh) are those of the README's Install section.
set -euo pipefail
cd "$(dirname "$0")/.."

readme=$(awk '/^## /{on = $0 == "## Install"; next} !on {next} /^```/{code = !code; if (code) print "--- block"; next} code' README.md)
page=$(.github/site-build.sh index.html | awk '
  sub(/^.*<pre[^>]*><code>/, "") {code = 1; print "--- block"}
  /<\/code><\/pre>/ {code = 0}
  code' | sed 's/<[^>]*>//g; s/&lt;/</g; s/&gt;/>/g; s/&amp;/\&/g')

[ -n "$readme" ] || { echo "::error::README.md has no code under ## Install"; exit 1; }
diff <(echo "$readme") <(echo "$page") || { echo '::error::site/index.html and the README install differently: copy the README blocks'; exit 1; }
