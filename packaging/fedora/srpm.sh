#!/bin/sh
# Makes the source package, with every crate in it, as packages are built without the internet.
# Usage, from the root of the repository: sh packaging/fedora/srpm.sh OUTPUT_FOLDER
set -eu
out=${1:?expected an output folder}
spec=packaging/fedora/rougarou.spec
# 0.2.0-alpha.1 for Cargo is 0.2.0~alpha1 for rpm, where "~" sorts before the finished version.
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | sed 's/-\([a-z]*\)\./~\1/')
grep -qx "Version: *$version" "$spec" || {
    echo "Cargo.toml and $spec do not have the same version ($version)" >&2
    exit 1
}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$out" "$work/.cargo"
cargo vendor --locked --versioned-dirs "$work/vendor" >"$work/config"
sed 's,^directory = .*,directory = "vendor",' "$work/config" >"$work/.cargo/config.toml"
tar -C "$work" -cJf "$work/rougarou-$version-vendor.tar.xz" .cargo vendor
# COPR checks out as another user than it runs this.
git -c safe.directory='*' ls-files -co --exclude-standard -z |
    tar --null -T - --transform "s,^,rougarou-$version/,S" -czf "$work/rougarou-$version.tar.gz"
rpmbuild -bs --define "_sourcedir $work" --define "_srcrpmdir $out" "$spec"
