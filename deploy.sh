#!/usr/bin/env bash
# Builds SKDrive's packages from master and publishes them as the latest GitHub release.
#   ./deploy.sh          builds, checks, asks, then publishes
#   ./deploy.sh --check  builds and checks the current commit, and publishes nothing
# Needs Docker, and gh signed in to GitHub. See docs/feats/packaging/design-packaging.md.
set -euo pipefail
cd "$(dirname "$0")"
repo=ShinkuKira21/SKDrive
stop() { echo "Stopped: $*" >&2; exit 1; }

case ${1:-} in
    '') publish=yes ;;
    --check) publish=no ;;
    *) stop "use ./deploy.sh or ./deploy.sh --check" ;;
esac
docker info >/dev/null 2>&1 || stop "Docker isn't running"

in_sync() {
    [ "$(git branch --show-current)" = master ] || stop "switch to master first"
    [ -z "$(git status --porcelain)" ] || stop "master has changes that aren't committed"
    git fetch --quiet origin master
    local here there
    here=$(git rev-parse HEAD) there=$(git rev-parse FETCH_HEAD)
    [ "$here" = "$there" ] || stop "master and GitHub differ. Push or pull first"
}

[ -z "$(git status --porcelain)" ] || stop "there are changes that aren't committed"
[ "$publish" = no ] || in_sync
commit=$(git rev-parse HEAD)
version=$(sed -n '/^\[workspace\.package\]/,/^\[/s/^version = "\(.*\)"$/\1/p' Cargo.toml)
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || stop "no version in Cargo.toml"
tag=v$version

again=no
if [ "$publish" = yes ]; then
    gh auth status >/dev/null 2>&1 || stop "sign in with gh auth login first"
    # The tag's own object comes first, and the commit it points at last.
    tagged=$(git ls-remote origin "refs/tags/$tag" "refs/tags/$tag^{}" | tail -1 | cut -f1)
    [ -z "$tagged" ] || [ "$tagged" = "$commit" ] || stop "$version is already released. Raise version in Cargo.toml, commit and push, then run this again"
    if gh release view "$tag" -R "$repo" >/dev/null 2>&1; then again=yes; fi
fi

# Only what is in the commit is built.
work="$PWD/target/deploy"
mkdir -p "$work/cache" "$work/out"
rm -rf "${work:?}/src" "${work:?}/out"
mkdir "$work/src" "$work/out"
git archive "$commit" | tar -x -C "$work/src"

echo "Building SKDrive $version from ${commit:0:7}"
docker build --quiet -t skdrive-build - < "$work/src/packaging/Dockerfile" >/dev/null
docker run --rm --user "$(id -u):$(id -g)" -e HOME=/tmp -e CARGO_HOME=/cache/cargo \
    -v "$work/src:/src" -v "$work/cache:/cache" -v "$work/out:/out" -w /src skdrive-build sh packaging/build.sh "$version" "$commit"

echo "Installing it on clean systems"
checks=()
for system in debian:13-slim ubuntu:24.04; do
    docker run --rm -v "$work/out:/out:ro" -v "$work/src/packaging/check.sh:/check.sh:ro" "$system" sh /check.sh &
    checks+=($!)
done
for c in "${checks[@]}"; do wait "$c" || stop "a package doesn't install"; done
(cd "$work/out" && sha256sum --check --quiet SHA256SUMS && ls -lh | awk 'NR > 1 {print "  " $5, $9}')

if [ "$publish" = no ]; then
    echo "Ready in $work/out. Nothing was published."
    exit
fi
read -r -p "Publish $tag to github.com/$repo as the latest release? [y/N] " answer
[[ $answer = [yY]* ]] || stop "nothing was published"
in_sync
[ "$(git rev-parse HEAD)" = "$commit" ] || stop "master moved while this was building. Run it again"

if [ "$again" = yes ]; then
    gh release upload "$tag" -R "$repo" --clobber "$work"/out/*
    gh release edit "$tag" -R "$repo" --latest
else
    gh release create "$tag" -R "$repo" --target "$commit" --latest --title "SKDrive $version" --notes "Built from $commit.

- **Debian 12 and later, Ubuntu 24.04 and later:** \`skdrive_${version}_amd64.deb\`
- **Fedora, Arch and others:** the \`.tar.gz\` or the \`.zip\`. Unpack it and run \`sh install.sh\`.

Then connect Google Drive with the steps in \`SETUP.md\`, or in the [README](https://github.com/$repo#try-it).
For 64-bit Intel and AMD PCs." "$work"/out/*
fi
