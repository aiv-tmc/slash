# Launch Checklist

Manual steps that cannot live in code. Tick them in order; the genesis
date is set only when every item in "Before the genesis date" is done.

## Repository settings (GitHub web UI)

- [ ] Add topics: `rust`, `blockchain`, `cryptocurrency`, `privacy`,
      `randomx`, `proof-of-work`, `p2p`, `libp2p`, `json-rpc`.
- [ ] Enable Discussions (Settings > General > Features) for launch-day
      coordination and node-operator support.
- [ ] Protect `main`: require the CI status checks (`unit`,
      `integration`, `clippy`, `fmt`) before merge; disallow force push.
- [ ] Pin the repository profile fields: website is the docs URL, the
      description already carries the one-liner.
- [ ] Create the release note draft for the genesis tag.

## Infrastructure

- [ ] Provision three seed VPSs per `deploy/runbook/SEED-RUNBOOK.md`.
- [ ] Create DNS A records `seed1`, `seed2`, `seed3` pointing at the
      seed VPSs; verify `dig +short seed1.slash-protocol.org`.
- [ ] Provision the public-RPC/status host per
      `deploy/runbook/PUBLIC-RPC.md`; set a 64-hex-char
      `SLASH_RPC_TOKEN` in its `.env`.
- [ ] Stand up the status page (`deploy/status/`) behind Caddy on the
      public host; verify it shows a live tip from a testnet node.
- [ ] Set up seed monitoring: uptime check on port 30333 of each seed
      (any external monitor with a TCP check is enough for launch).

## Code and release

- [ ] Merge the launch-checkpoint wiring described in
      `docs/GENESIS.md` section 5 before the tag (table stays empty
      until block 2016 is verified).
- [ ] Cut the genesis tag `<version>` (no `v` prefix; the Release workflow matches `[0-9]*.[0-9]*.[0-9]*`) and confirm the Release workflow
      publishes: 4 tarballs + Windows tarball, checksums, SBOM, cosign
      signature, provenance attestation.
- [ ] Verify a downloaded binary before announcing:

      ```sh
      sha256sum -c slash-node-x86_64-linux.tar.gz.sha256
      cosign verify-blob --signature slash-release.sig           --certificate-oidc-issuer https://token.actions.githubusercontent.com           --certificate-identity-regexp https://github.com/aiv-tmc/slash           slash-node-x86_64-linux.tar.gz
      ```

- [ ] Confirm the container image `ghcr.io/aiv-tmc/slash:<version>` pulls
      and the healthcheck passes (`docker run --rm -p 9944:9944 ...` then
      `getTip`).

## Launch day

- [ ] Coordinator starts the genesis node on a fresh datadir
      (`docs/GENESIS.md` section 2).
- [ ] Publish the genesis hash (from `getBlock 0`) on the website and in
      the announcement thread.
- [ ] Seeds join; status page switches from testnet to mainnet RPC.
- [ ] Post-launch: watch the difficulty-1 window, record the block-2016
      hash from three independent nodes, propose the first checkpoint.

## Announcement channels

Drafts ready before T-0 (content is a marketing task, not code):

- [ ] BitcoinTalk ANN thread (specs, guides, genesis hash).
- [ ] Show HN post focused on the PMIS design.
- [ ] r/rust + r/MoneroMining posts with mining guides.
- [ ] Twitter/X launch thread.
