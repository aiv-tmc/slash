# Mainnet Genesis & Launch Plan

Status: pre-genesis. This document is the single source of truth for the
mainnet launch: the consensus facts that constrain it, the day-one
procedure, and the policies that apply until the network stabilizes.

All parameter values below are read from `src/chain/params.rs`,
`src/chain/difficulty.rs`, and `src/chain/pow.rs`; treat the code as
canonical and this document as its operational reading.

## 1. Consensus parameters that matter at launch

| Parameter | Value | Source |
|---|---|---|
| Network identifier | `/slash/1.0.0` | `MAINNET_ID` |
| Target block time | 300 s (5 min) | `TARGET_BLOCK_TIME_SECS` |
| Retarget interval | 2,016 blocks | `DIFFICULTY_ADJUSTMENT_INTERVAL` |
| Retarget clamp | max 4x up / 4x down per interval, floor 1 | `difficulty_for_height` |
| Initial subsidy (era 0) | 500 cells | `SUBSIDY_INITIAL` |
| Halving interval | 420,480 blocks (~7 years at target) | `HALVING_INTERVAL` |
| Minimum difficulty | 1 | `difficulty_for_height` floor |
| Maximum reorg depth | 100 blocks | `MAX_REORG_DEPTH` |
| Maximum side forks | 100 | `MAX_SIDE_FORKS` |
| PoW predicate | `u64::from_le(RandomX(input)[..8]) % difficulty == 0` | `verify_pow` |

## 2. Chain identity and the genesis block

- The genesis block is implicit at height 0: a node with an empty data
  directory constructs the same genesis deterministically (pinned by
  `test_genesis_chain_id`). There is no premine transaction and no
  configuration choice at genesis time — the only launch decision is the
  crate version, because `MAINNET_ID` tracks it.
- `MAINNET_ID` is part of every signature hash. Any consensus-affecting
  change after genesis requires a new network identifier and is a fork;
  before genesis it is free. Rule: **no consensus code changes after the
  genesis tag is cut.**
- Genesis-day procedure:
  1. Tag `1.0.0` (or the current version) and let the Release workflow
     publish binaries; the tag commit is the genesis software.
  2. The launch coordinator starts the first node on a fresh datadir and
     records `getBlock 0` — height, hash, time.
  3. The three seed operators start seeds from the same tag; the
     coordinator publishes the genesis hash on the website and in the
     launch announcement within the first hour.
  4. Every participant verifies: start a node, confirm `getTip`
     advances and `getBlock 0` matches the published hash.

## 3. The difficulty-1 bootstrap window

`difficulty_for_height` returns 1 for every height up to and including
the first retarget, which happens at height 2017 (the window of blocks
1..=2016 closes at height 2016). Practical consequences:

- From height 1 to 2016 every RandomX hash satisfies the PoW predicate.
  Blocks will arrive as fast as the mining loop can iterate — seconds or
  faster on one machine. This is the launch race: whoever mines in this
  window accumulates era-0 subsidy at minimal cost.
- The first retarget measures the 2016-block window and rescales with the
  4x clamp; the second and third windows (up to height ~6048) complete the
  calibration. Expect block times to swing during this phase.
- Policy: treat the chain as **unstable until height 6048** (~3 weeks at
  target time). Exchanges, OTC desks, and the bonding-curve treasury UI
  must not enable deposits before height 6048 unless they enforce the
  confirmation policy in section 4.

## 4. Confirmation policy until stabilization

`MAX_REORG_DEPTH = 100` means the node refuses reorgs deeper than 100
blocks by construction; the policy below adds margin on top.

| Counterparty type | Minimum confirmations | Rationale |
|---|---|---|
| Retail wallets, P2P transfers | 6 | Standard PoW practice |
| Merchants and services | 101 | One past the reorg ceiling |
| Exchanges, custody, treasury | 144 (12 h) | Reorg ceiling plus one retarget margin |
| Treasury signer operations | 1,008 (3.5 days) | First month only |

Review the policy at height 6048 and publish the relaxed table with the
checkpoint list (section 5).

## 5. Checkpoints

The checkpoint gate (`meta.rs`) and checkpoint persistence exist and are
covered by tests, but nothing populates the table in production yet —
the map starts empty on every node. Launch task, to be merged **before**
the genesis tag:

1. Add to `src/chain/params.rs`:

   ```rust
   /// Launch checkpoints, populated after genesis. Every entry is a
   /// consensus commitment: nodes without it reject the checkpointed
   /// history, so the table ships in code, never in config.
   pub const LAUNCH_CHECKPOINTS: &[(u64, [u8; 32])] = &[
       // (2016, <hash of block 2016>) inserted after the first retarget,
       // then one entry every 2,016 heights, each independently verified
       // by at least three operators before inclusion.
   ];
   ```

2. In `Chain::new`, seed `self.checkpoints` from `LAUNCH_CHECKPOINTS`
   instead of starting empty.

3. First entry goes in once block 2016 is buried under at least 100
   blocks, verified by three operators against their own nodes. A
   checkpoint mismatch is a permanent rejection, so verification is
   mandatory, not ceremonial.

## 6. Treasury signer custody

The treasury signer key controls all non-coinbase treasury transactions
until `dao_v1` activates.

- Generate the key on an offline machine; never touch the network with
  the secret material.
- Split the seed with Shamir 2-of-3 across three geographically separate
  custodians; document the recovery runbook offline.
- Once `dao_v1` activates, treasury movements execute only through
  passed proposals and the legacy signer loses authority; a signer
  rotation payload is the supported path if the key is ever suspected
  compromised (`rotation_payload_replaces_signer_at_execution`).

## 7. Seeds and public RPC

- Bootstrap seeds `seed1..3.slash-protocol.org` are compiled into the
  node; see `deploy/runbook/SEED-RUNBOOK.md` for VPS provisioning and
  `deploy/runbook/PUBLIC-RPC.md` for safely exposing read-only RPC.
- Seeds run the release image with no miner key and loopback RPC; the
  public RPC endpoint is a separate node with `--rpc-external
  --rpc-token`.

## 8. Timeline

| Time | Action |
|---|---|
| T-14 days | Genesis date announced; genesis tag candidate frozen |
| T-7 days | Release workflow dry-run on a pre-release tag; seed VPS provisioned; status page live on testnet data |
| T-2 days | Final go/no-go: CI green on the release commit, `cargo test --locked` green locally, seed DNS resolves |
| T-0 | Coordinator starts genesis node; seeds join; genesis hash published |
| T+1 h | Community mining begins; first blocks race at difficulty 1 |
| T+2 w | First retarget analyzed; checkpoint 2016 proposed and verified |
| T+3 w | Height 6048: stabilization review, confirmation policy relaxed, exchanges enabled |

## 9. Abort criteria

Abort (do not launch, or halt and re-announce) if any of these holds at
go/no-go:

- CI is red on the release commit, or any consensus test was skipped.
- Fewer than two seed VPSs are provisioned and resolving.
- A consensus-affecting change landed after the tag candidate was cut.
- A Critical or High severity report in SECURITY.md categories is open
  without a fix.
