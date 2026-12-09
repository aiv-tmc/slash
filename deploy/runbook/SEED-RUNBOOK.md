# Seed Node Runbook

Provisions one seed host. The three seeds (`seed1..3.slash-protocol.org`)
are compiled into the node as the default bootstrap set; each seed runs
this procedure on its own VPS.

## 1. VPS sizing

- 1 vCPU / 2 GB RAM / 40 GB disk is sufficient for launch (state grows
  with dirty pages; clean pages stay virtual until touched).
- Ubuntu 24.04 LTS. Static IPv4. A DNS A record `seedN.slash-protocol.org`
  pointing at the IP, created **before** go/no-go.

## 2. Base setup

```sh
sudo apt-get update && sudo apt-get upgrade -y
sudo apt-get install -y ufw curl jq

# Unprivileged service user with a dedicated data directory.
sudo useradd -r -m -d /var/lib/slash -s /usr/sbin/nologin slash
sudo mkdir -p /etc/slash

# Firewall: p2p port public; RPC stays loopback-only on seeds.
sudo ufw allow 30333/tcp comment 'slash p2p'
sudo ufw allow OpenSSH
sudo ufw --force enable
```

## 3. Install the node

Binary (from a GitHub release; verify the checksum first):

```sh
curl -fsSLO https://github.com/aiv-tmc/slash/releases/download/1.0.0/slash-node-x86_64-linux.tar.gz
curl -fsSLO https://github.com/aiv-tmc/slash/releases/download/1.0.0/slash-node-x86_64-linux.tar.gz.sha256
sha256sum -c slash-node-x86_64-linux.tar.gz.sha256
tar -xzf slash-node-x86_64-linux.tar.gz
sudo install -o root -g root -m 0755 slash-node /usr/local/bin/slash-node
```

Or containerized (equivalent; the image tag matches the version):

```sh
docker pull ghcr.io/aiv-tmc/slash:1.0.0   # multi-arch; picks host arch
```

## 4. systemd service

```sh
sudo cp deploy/systemd/slash-node.service /etc/systemd/system/slash-node.service
sudo systemctl daemon-reload
sudo systemctl enable --now slash-node
systemctl status slash-node --no-pager
journalctl -u slash-node -f
```

Seeds take the defaults: no miner key, loopback RPC, p2p on 30333. Do
**not** pass `--rpc-external` on a seed; the public RPC endpoint is a
separate node per `PUBLIC-RPC.md`.

## 5. Verify the seed is useful

From any outside machine:

```sh
# The status page's own health call; a reachable seed answers getTip.
curl -fsS -X POST -H 'Content-Type: application/json'   -d '{"jsonrpc":"2.0","method":"getTip","params":[],"id":1}'   http://seedN.slash-protocol.org:9944/   # only from the seed host itself;
                                          # externally, watch port 30333
nc -z seedN.slash-protocol.org 30333 && echo "p2p reachable"
```

Confirm the node dials its peers: `journalctl -u slash-node | grep -i 'dial\|identify'`.

## 6. Operations

- **Upgrade:** `systemctl stop slash-node`, install the new binary,
  `systemctl start slash-node`. The manifest + journal recover the state;
  never delete `/var/lib/slash` during an upgrade.
- **Pruned seed:** for long-lived seeds switch the unit to
  `--pruned` (keeps the last 10,000 blocks) once the chain is past
  height 10,000.
- **Monitoring:** TCP check on 30333 from an external monitor, plus
  `getTip` on loopback every 60 s; alert when the tip does not advance
  for 30 minutes (six target block times).
- **Backups:** the node rebuilds state from blocks, so copying
  `/var/lib/slash` after a clean stop is a sufficient cold backup.
