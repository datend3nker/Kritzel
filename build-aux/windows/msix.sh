#!/usr/bin/env bash
# Packs the folder from bundle.sh into an MSIX package for the Microsoft
# Store:
#
#   build-aux/windows/msix.sh 0.1.0
#
# writes dist-msix/kritzel-0.1.0.msix. The package is not signed; the
# Store signs it on upload. Windows only installs signed packages, so
# this file is for uploading, not for installing by hand.
#
# Run it from the repository root in the same MSYS2 UCRT64 shell as
# bundle.sh, after bundle.sh. Not tested on a real Windows machine yet.

set -euo pipefail

version=${1:?usage: msix.sh VERSION, for example 0.1.0}
dist=dist
package=dist-msix/package

# MSIX versions have four numbers, and the Store requires the last one to
# be 0. A pre-release suffix like "-beta.1" is dropped, so two betas of
# the same version get the same MSIX version; the Store refuses the second
# upload, so each upload needs a new version number.
msix_version="${version%%-*}.0"

rm -rf dist-msix
mkdir -p "$package/Assets"
cp -r "$dist"/. "$package/"
sed "s/@VERSION@/$msix_version/" build-aux/windows/AppxManifest.xml >"$package/AppxManifest.xml"

# The logos the manifest names, drawn from the app icon with rsvg-convert
# (MSYS2 package mingw-w64-ucrt-x86_64-librsvg).
icon=data/icons/hicolor/scalable/apps/io.github.datend3nker.Kritzel.svg
rsvg-convert -w 50 -h 50 -o "$package/Assets/StoreLogo.png" "$icon"
rsvg-convert -w 150 -h 150 -o "$package/Assets/Square150x150Logo.png" "$icon"
rsvg-convert -w 44 -h 44 -o "$package/Assets/Square44x44Logo.png" "$icon"

# MakeAppx comes with the Windows SDK, which the GitHub Windows runners
# have. The newest installed version is used. Its options start with a
# slash, which MSYS2 would turn into a path without MSYS2_ARG_CONV_EXCL.
makeappx=$(ls -d "/c/Program Files (x86)/Windows Kits/10/bin/"10.*/x64/makeappx.exe | sort -V | tail -n 1)
MSYS2_ARG_CONV_EXCL='*' "$makeappx" pack /o \
    /d "$(cygpath -w "$package")" \
    /p "$(cygpath -w "dist-msix/kritzel-$version.msix")"

echo "Packed dist-msix/kritzel-$version.msix"
