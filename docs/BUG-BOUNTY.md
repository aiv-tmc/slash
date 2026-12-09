# Bug Bounty

Slash pays for vulnerabilities in the mainnet consensus and economic
layer. Report per SECURITY.md; this file defines the money, the scope,
and the rules.

## Rewards

| Severity | Definition (from SECURITY.md) | Reward |
|---|---|---|
| Critical | Consensus failure, infinite minting, key extraction, remote node compromise, emission schedule violation | $100 |
| High | Network partition, RCE, fund theft, mempool DoS, treasury buy/sell replay or double-mint | $50 |
| Medium | Information disclosure, performance degradation, FFI panic escaping into the host process | $20 |
| Low | Defense in depth, non-exploitable bugs | Public credit; no cash reward |

## Scope

In scope:

- Consensus: coinbase shape and amount, PoW target validation, subsidy
  schedule, retarget arithmetic, reorg handling.
- Economic layer: treasury signer enforcement, bonding-curve buy/sell
  pairing and payout math, fee-vault claims, mandatory fees.
- P2P: mempool admission, request budgets, ban/eviction logic, onion
  replay protection.

Out of scope:

- Vulnerabilities in dependencies without a demonstrable impact on
  Slash through a Slash attack path.
- Self-hosted node misconfiguration (open control RPC without a token).
- Findings already covered by an open issue or a known ignored advisory.

## Rules

- Demonstrate impact on the **testnet** or a local multi-node setup.
  Attacking the mainnet to prove a finding disqualifies the report.
- Responsible disclosure per SECURITY.md: no public discussion before a
  fix is released.
- First reporter wins; duplicates get credit, not cash.
- Rewards are confirmed at acknowledgment (Critical/High amounts are
  fixed; Medium is confirmed after triage) and paid within 30 days of
  the fix release, in USDC or cells at the reporter's choice.
- The program and amounts are set by the treasury signer until
  `dao_v1` activates; the DAO may adjust them afterwards.

## Contact

security@slash-protocol.org — see SECURITY.md for the disclosure
process and response-time commitments.
