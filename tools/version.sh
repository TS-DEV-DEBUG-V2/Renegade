#!/bin/sh
# Puts the version of a release into the forms on GitHub: tools/version.sh 1.2.3
# The release workflow does this. The website asks GitHub for the newest release by itself.
set -eu
case "$1" in *[!0-9.]* | "") echo "not a version: $1" >&2; exit 1 ;; esac
cd "$(dirname "$0")/.."
for form in .github/ISSUE_TEMPLATE/*.yml; do
    sed -i "s/\(label: \"Version of Renegade\", placeholder: \)[0-9.]*/\1$1/" "$form"
done
