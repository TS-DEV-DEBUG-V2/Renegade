#!/bin/sh
# Gets Microsoft's shader compiler for DirectX 12, which releases bring along, from its official release on GitHub.
# usage: tools/dxc.sh <folder> [the ZIP, if it is here already]
set -e
version=v1.10.2611
file=dxc_2026_11_26.zip
sum=c3a3a2ae487b80907671eb2b141749a875fe316f50de228d1bf20eb96374f113
to=$1
[ -d "$to" ] || { echo "usage: tools/dxc.sh <folder> [zip]" >&2; exit 2; }
for tool in curl sha256sum find mktemp basename; do
    command -v $tool > /dev/null || { echo "::error::tools/dxc.sh needs $tool"; exit 1; }
done
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
zip=$2
if [ -z "$zip" ]; then
    zip=$work/$file
    curl -sSfL --retry 3 -o "$zip" "https://github.com/microsoft/DirectXShaderCompiler/releases/download/$version/$file"
fi
# Nothing else than what was looked at gets into a release.
echo "${DXC_SUM:-$sum}  $zip" | sha256sum -c - >&2
mkdir "$work/all"
# Windows has a tar that knows ZIP files. unzip is not everywhere, and only warns about how this one writes its folders.
tar=$(cygpath "${SYSTEMROOT:-}" 2> /dev/null || true)/System32/tar.exe
if [ -x "$tar" ]; then
    "$tar" -xf "$(cygpath -w "$zip")" -C "$(cygpath -w "$work/all")"
else
    unzip -q "$zip" -d "$work/all" || [ $? = 1 ]
fi
for name in dxcompiler.dll dxil.dll; do
    found=$(find "$work/all" -ipath "*/x64/$name" | head -1)
    [ -n "$found" ] || { echo "there is no $name for x64 in $file" >&2; exit 1; }
    cp "$found" "$to/$name"
done
# Its license has to come along.
mkdir -p "$to/licenses"
find "$work/all" -type f \( -iname "LICENSE*" -o -iname "ThirdPartyNotices*" \) | while read -r text; do
    cp "$text" "$to/licenses/DirectXShaderCompiler-$(basename "$text")"
done
ls "$to/licenses" | grep -qi license || { echo "there is no license in $file" >&2; exit 1; }
echo "DirectXShaderCompiler $version"
