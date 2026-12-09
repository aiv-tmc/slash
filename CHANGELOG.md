# Changelog

All notable changes to the Slash node are documented here. The format
follows Keep a Changelog and the project adheres to semantic versioning
for the node crate (the version is also part of the network identifier,
so every consensus-affecting change is a version change).

## [Unreleased]

### Added

- Testnet faucet binary (`slash-faucet`, builds with `--features
  test-utils` only): pays a configurable amount of cells per address
  with IP/address cooldowns and a daily cap, funding itself from ranges
  paid to its key and tracking its unspent set by scanning blocks via
  the node's JSON-RPC.

### Fixed

- Faucet compile errors: mixed-type slice literal in the secret-file
  write, missing `SystemTime` import, `StatusCode` namespace misuse,
  ambiguous `Vec` type in the packing-run selection, and the
  `rpassword` error type in the password prompt.

## [1.0.0] - 2026-12-09

### Added

- Initial public release of the Slash node: cell-based ledger with
  paged multi-input state (PMIS), RandomX proof-of-work, halving
  emission schedule with perpetual slot tail, version-bits soft-fork
  governance, on-chain DAO with memo-riding proposals and votes, 3-hop
  onion-routed transactions, bonding-curve treasury, JSON-RPC API, C
  FFI, and crash-consistent storage with snapshots and a recovery
  journal.
- Release workflow producing signed, checksummed binaries for
  Linux (x86_64, aarch64), macOS (x86_64, aarch64), and Windows
  (x86_64), an SPDX SBOM, keyless cosign signatures, and build
  provenance attestations, plus multi-arch container images.
- `docs/GENESIS.md` — mainnet genesis and launch plan.
- `docs/BUG-BOUNTY.md` — public bug bounty amounts, scope, and rules.
- `docs/LAUNCH-CHECKLIST.md` — repository and infrastructure checklist.
- `deploy/` — systemd unit, seed-node compose stack, static status page,
  and seed / public-RPC runbooks.

### Fixed

- Cross-compiled aarch64-linux release builds link with
  `aarch64-linux-gnu-gcc` instead of the host `cc`.
- The SBOM artifact is now uploaded and attached to the GitHub release
  (previously referenced but never present, which would fail the
  release with `fail_on_unmatched_files`).
