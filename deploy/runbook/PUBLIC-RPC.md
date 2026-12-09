# Public RPC Runbook

Exposes read-only JSON-RPC for wallets and the status page without
opening a control surface. Run this on a dedicated host (or alongside
the seed stack via the `public` compose profile).

## Threat model

- `getTip`, `getBlock`, `getBalance`, `getDifficulty`, `getPageProof`,
  `sendRawTx` are unauthenticated read/relay methods; anyone may call
  them. `stop` and `mine` are control methods.
- `--rpc-external` without `--rpc-token` is refused by the node at
  startup: keep the token strong and private. The token travels in the
  request body, never in a URL or header, so it does not leak into
  proxy logs.
- The mainnet confirmation policy in `docs/GENESIS.md` applies to every
  balance this endpoint reports: during the bootstrap window treat all
  data as unstable.

## 1. Token

```sh
openssl rand -hex 32   # 64 hex chars; store in /etc/slash/slash-node.env, mode 0600
```

## 2. Compose stack

```sh
cp deploy/compose/slash-node.env.example .env
# set SLASH_RPC_TOKEN and SLASH_STATUS_DOMAIN
docker compose -f deploy/compose/docker-compose.seed.yml --profile public up -d
```

The `rpc` node binds 127.0.0.1:9944 on the host; Caddy serves
`deploy/status/` on 443 and reverse-proxies `/rpc` to it. The JSON-RPC
methods the page uses (`getTip`, `getDifficulty`) are token-free; control
methods still require the token even through the proxy.

## 3. Firewall

```sh
sudo ufw allow 80/tcp
sudo ufw allow 443/tcp
# 9944 stays closed to the outside; only Caddy talks to the node.
```

## 4. Verify

```sh
curl -fsS -X POST -H 'Content-Type: application/json'   -d '{"jsonrpc":"2.0","method":"getTip","params":[],"id":1}'   https://status.slash-protocol.org/rpc

# Control methods must fail without the token even externally:
curl -s -X POST -H 'Content-Type: application/json'   -d '{"jsonrpc":"2.0","method":"stop","params":[],"id":1}'   https://status.slash-protocol.org/rpc    # expect an auth error
```

## 5. Hardening beyond launch

- Put Cloudflare (or any CDN with WAF) in front of the status domain and
  rate-limit `/rpc`; JSON-RPC is POST-only, which cheaply filters scans.
- Fail2ban on repeated 4xx from the same peer.
- Log `sendRawTx` submissions (they are public relay data) and alert on
  bursts — mempool flooding shows up here first.
- Rotate `SLASH_RPC_TOKEN` on any suspicion of exposure and restart the
  rpc container.
