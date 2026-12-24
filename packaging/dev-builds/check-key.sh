#!/usr/bin/env bash
# Signs a probe with the private key in CARGO_PACKAGER_SIGN_PRIVATE_KEY and checks it with the
# public key PhotoRig Dev is built with, so that nothing the app would refuse is ever published.
#
# Usage: packaging/dev-builds/check-key.sh <public key file>
set -euo pipefail

public_key="$1"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

echo probe >"$work/probe"
cargo packager signer sign "$work/probe" >/dev/null
# Both files are in the base64 form cargo-packager writes; minisign takes them decoded.
base64 -d "$public_key" >"$work/public"
base64 -d "$work/probe.sig" >"$work/probe.minisig"
minisign -Vm "$work/probe" -p "$work/public" -x "$work/probe.minisig"
