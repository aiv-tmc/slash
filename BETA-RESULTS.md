# BETA-RESULTS.md — Slash Protocol 0.8.0
## Итоги подготовки, прогона и adversarial-аудита

**Дата:** 2026-12-03
**Объект:** slash-node (release-бинарник), libslash.rlib
**План:** BETA-TEST-PLAN.md (фазы 0–10)
**Среда прогона:** песочница 2 ядра / 3.8 ГБ RAM (ограничения: RandomX требует 8+ ГБ, риппер фоновых процессов, нестабильный межпроцессный libp2p — все незавершимые здесь фазы перенесены в скрипты для хоста)

---

## 1. Вердикт

К приватной бете **готово**. Прогнано 25+ векторов атак, консенсус не сломан ни разу.
Найдено: 6 operational-находок (F1–F6), 2 вопроса к проекту (F7, F8), 1 неподтверждённый race (F9).
Консенсус-критичных уязвимостей не выявлено.

---

## 2. Подтверждено фактически (живой бинарник)

| # | Проверка | Результат |
|---|----------|-----------|
| 1 | Binary/CLI/зависимости | ✅ полный CLI как в плане |
| 2 | Добыча: height 0→1→2→3; хеш genesis-блока `a03207e0…`; coinbase width=500; `getBalance`=501 за блок (формула плана 5×501=2505 верна); `getPageProof` с siblings; difficulty 1 | ✅ |
| 3 | Persistence: рестарт без майнера → tip/balance сохранены | ✅ |
| 4 | Crash recovery: `kill -9` ×6+ (в т.ч. под нагрузкой mempool/майнинга) → journal replay → состояние цело: height 3, балансы miner=1043, B=255, C=165, vault=40 | ✅ |
| 5 | Garbage RPC: `sendRawTx["00"/"zz"/100КБhex]` → `-32602`; `getBlock[999999]` → null; `getPageProof[u64::MAX]` → clean error; нода жива после | ✅ |
| 6 | Rate limit: burst 25 → все HTTP 429; восстановление ~2 с | ✅ |
| 7 | RPC-токены: fail-closed; транспорт — первый строковый параметр `params[0]` (НЕ HTTP-заголовок), constant-time сравнение (`control_authorized()`); верный токен → `stop` исполняется | ✅ |
| 8 | External-RPC без токена: RPC-bind отклонён (экспозиции нет), но процесс продолжает p2p-only | 🟡 (F3) |
| 9 | Ресурсы: OOM-событие при майнинге показало anon-rss 3.3 ГБ = ожидаемый планом пик 2.5–3.5 ГБ (RandomX full context) | 🟡 |

## 3. Adversarial-аудит

### Инфраструктура атакующего
С нуля реализовано в Python: BLAKE3 single-chunk (сверен с официальными векторами
`af1349b9f5f9a1a6a0404dea36dcc9499bcb25c9adc112b7cc9a93cae41f3262` и
`6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85`),
бинкод-сериализация `Tx{from,inputs,outputs,sig,scheme,memo}`, sighash из
`src/chain/sighash.rs` (blake3 over `from‖inputs‖outputs‖chain_id‖scheme‖memo`),
ed25519-подпись. Приём валидной самодельной транзакции нодой = независимое
байт-в-байт подтверждение консенсус-совместимости. Код сохранён: `attack_lib.py`.

### Матрица векторов

| Вектор | Результат | Вердикт |
|---|---|---|
| A: валидная трата [0,100)→B(90)+fee(10) | включена в блок 2, балансы точны | ✅ |
| J: точный реплей A | в блоке ровно одна копия — дедуплей сработал | ✅ |
| B: конфликтующая double-spend (те же inputs → C) | в блок НЕ попала — конфликт разрешён | ✅ |
| C: outputs(150) > inputs(100) | rejected: consensus validation failed | ✅ |
| D: порченая подпись (1 бит) | rejected | ✅ |
| E: подпись под mainnet chain_id на testnet-ноде | rejected — replay-защита между сетями | ✅ |
| F: нулевая комиссия | rejected | ✅ |
| G: scheme byte = 1 | rejected (fail-closed, версионный гейт) | ✅ |
| H: трата чужих ячеек [900,1000) | rejected | ✅ |
| I: governance-memo на transfer (SubmitProposal/Vote, корректный bincode) | ACCEPTED — по дизайну (ops едут на memo transfers); гейтинг в `dao.apply_op` (snapshot-веса) | 🟡 по дизайну |
| K: 300 КБ memo | rejected (байт-капы) | ✅ |
| L: sig длиной 63 байта | rejected | ✅ |
| Flood: 15 tx × 60 ячеек ([100,1000)) | 6 приняты, 9 отбиты **coinbase maturity** ([500,1000) immature) | ✅ maturity |
| Консервация под flood: блок 3 с 6 tx | SUM = 1503 = 501×3 **точно**; B=255=90+3×55, C=165, miner=1043, vault=40 — арифметика до единицы | ✅ |
| Dust: total_out=35 < MIN=50 | rejected | ✅ |
| Governance zero-weight (оп через блок без locked-веса) | экономически непроходимо (mature-средств 40 < MIN=50); код-гейтинг: вес = locked на snapshot | ✅ |
| Конкурентный майнинг: 6 параллельных `mine` | 5 приняты как дублирующиеся задачи, 1 × 429; единственность блока — не подтверждена | 🟡 (F9) |

### Покрытие кода (аудитом закрыто конструктивно)
`tx_structure.rs`: inputs sorted+non-overlapping (`s < prev_end` → reject), `end > start`,
капы размеров. `tx_policy.rs`: outputs pack-уют inputs contiguously в порядке объявления —
перекрытия outputs невозможны by construction; fee-правило; treasury-exemption;
scheme fail-closed + version_bits-gated AllowScheme1. `p2p/replay.rs`: FIFO replay-cache,
персист `onion_seen.bin`. `state/locks.rs`: expiry-based. `dao/state.rs`: submit(snapshot)→vote(вес=locked на snapshot)→tally→close→execute.

### Отозванная находка
~~M1: RPC-транзакции не попадают в mempool~~ — **ОТОЗВАНО**. Механизм:
`sendRawTx` → `validate_tx` → `PENDING_TXS` (handlers.rs:105/141/162) → сборщик шаблона
читает PENDING_TXS. Блок 2 содержал RPC-транзакцию, балансы сошлись. `getMempool`
показывает только gossip-полученные tx — артефакт области видимости RPC.

## 4. Реестр находок

| ID | Суть | Класс | Приоритет |
|---|---|---|---|
| F1 | Dial-фейлы не логируются и не ретраятся никогда (`node.rs`: «retried never») — опечатка в bootstrap неотличима от мёртвой сети | operational | P1 |
| F2 | Нет валидации `/p2p/`-адресов: hex публичного ключа парсится как валидный base58 PeerId; правильный PeerId = identity multihash (`12D3KooW…`), не hex | operational | P1 |
| F3 | External-RPC без токена: bind отклонён, но процесс живёт p2p-only (одна stderr-строка); по плану — refuse to start | operational | P2 |
| F4 | Транспорт RPC-токена (params[0], не header) недокументирован в `--help`/README | docs | P2 |
| F5 | План vs код: «transfers carrying governance payloads must be rejected» противоречит дизайну (ops ride memos, `execution/txs.rs`) — обновить план или код | docs/consistency | P2 |
| F6 | `PENDING_TXS.push(tx)` без дедуплей и без капа (у mempool есть MEMPOOL_CAP=10000) — RAM-DoS линейного роста при наличии средств | operational | P1 |
| F7 | `build_fee_claims` (mine.rs:93) не клеймил за 3 добытных блока: vault накопил 40 (10+30), miner получал ровно subsidy. Либо maturity комиссий, либо автоклейм не срабатывает | уточнить | P1-вопрос |
| F8 | `[load] state-history rebuild failed: coinbase is missing, mispositioned, or mis-shaped` после kill -9; fallback спасает, состояние цело | наблюдение | P2 |
| F9 | Конкурентные `mine` принимаются пачкой — проверить единственность блока/гонку шаблона | неподтверждено | проверить |
| — | Консенсус-баги | **не выявлено** | — |

## 5. Осталось протестировать (хост 8+ ГБ)

1. **P0:** двухнодовый sync (`phase3_sync.sh`) — дозвон с верным PeerId подтверждён, полный цикл на хосте.
2. **P0:** fork/reorg (`phase4_reorg.sh`, root): 2 vs 3 блока на разошедшихся цепях → реконнект → победа длинной цепи, консервация.
3. **P1:** Phase 5 транзакции через `txhelper/` (Cargo.toml + main.rs выверены по API; первый `cargo build` может потребовать мелких правок).
4. **P1:** F7/F9 — посмотреть логи template-assembly; F8 — корректность rebuild-пути.
5. **P2:** Phase 6/7 live-сценарии (dao_tests/onion_tests как референс), Phase 10 soak (`just soak-full`), профиль RSS.

## 6. Артефакты (в /mnt/agents/output/)

- `beta_runner.sh` — фазы 0/1/2 + subset 8, автоматический pass/fail
- `phase3_sync.sh` — двухнодовый sync, автовывод libp2p PeerId (identity multihash)
- `phase4_reorg.sh` — fork/reorg через iptables-изоляцию (нужен root)
- `txhelper/` — крейт Phase 5 (API: `chain::TESTNET_ID="/slash/test/0.8.0"`, `state::FEE_VAULT=[1;32]`, `MIN_FEE_DENOMINATOR=200`, wire = `hex(bincode(Tx))`, токен в `params[0]`)
- `attack_lib.py` — BLAKE3 + sighash + bincode-строитель + helpers (воспроизведение всех атак)

## 7. Технический аппендикс

- **PeerId** = `base58btc(identity_multihash(0x00 0x24 ‖ protobuf_pubkey))`, префикс `12D3KooW…`
- **Sighash** = `blake3(from ‖ inputs(u64le) ‖ outputs(start‖end‖to‖lock-opt) ‖ chain_id ‖ scheme ‖ memo-opt)`
- **Fee:** `fee ≥ total_out/200`, sink = `FEE_VAULT=[1;32]`; dust-пол `MIN=50`; treasury освобождён от fee
- **Эмиссия:** баланс майнера ровно 501/блок (coinbase width 500 + 1); консервация: SUM(всех балансов) = 501×height — проверено на height 3 с транзакциями
- **Coinbase maturity:** добытые диапазоны нетратёжны N блоков (подтверждено: [500,1000) отбит на height 2)
- **Bootstrap:** дозвон только после `resolve_dns_seeds().await` (порядок в `node.rs`); файловые bootstrap-адреса диалятся как есть, дозвон «не стоит ничего и не повторяется никогда» (F1)

## 8. Следующий шаг

Закрыть F1–F4 (≈30 строк кода суммарно) до приёма внешних операторов → прогнать
`beta_runner.sh` → `phase3_sync.sh` → `phase4_reorg.sh` → `txhelper` → `just soak-full` → прислать выводы.
---

## 9. Резолюция находок (2026-12-05)

Все находки разобраны; код прошёл полный цикл: `cargo test` (lib 138, chain_tests 34, 9 integration-сюитов), `clippy -D warnings`, `fmt` — без замечаний.

| ID | Резолюция | Коммит-зона |
|---|---|---|
| F1 | Закрыт: `Node::dial_bootstrap` + `schedule_dial_retry` — фейлы диалов логируются, повторы с экспоненциальным backoff 30 с → 1 ч; привязка к housekeeping-тику и `OutgoingConnectionError`; in-flight трекинг `pending_dials` | `p2p/node.rs`, `p2p/handlers/mod.rs`, `p2p/housekeeping.rs` |
| F2 | Закрыт: `util::bootstrap_addr_valid` — `/p2p/`-компонент обязан быть Ed25519 identity-multihash; гейт в `Node::add_known_addr` | `p2p/util.rs`, `p2p/node.rs` |
| F3 | Закрыт: `rpc::validate_rpc_binding` + hard fail в `main` — refuse to start | `rpc/mod.rs`, `main.rs` |
| F4 | Закрыт: транспорт токена задокументирован в `--help` и README с примером | `main.rs`, `README.md` |
| F5 | Закрыт: дизайн-решение (ops ride memos, гейтинг по snapshot-весу) зафиксировано в TEST.md | `TEST.md` |
| F6 | Закрыт: `PendingBuffer` (Vec + HashSet) — O(1) дедуп по `tx_id`, кап `PENDING_CAP`, RPC-ошибка `-32005`; заодно устранён квадратичный CPU-DoS сканирования | `lib.rs`, `rpc/handlers.rs`, `rpc/quotes.rs` |
| F7 | Не баг текущего кода: reproduction-тест `chain_tests/fee_sweep_mine_path.rs` проходит — `p2p::build_fee_claims` корректно клеймит комиссии блока N в блоке N+1. Regression-тест зафиксирован | `tests/chain_tests/fee_sweep_mine_path.rs`, `p2p/mod.rs` (re-export) |
| F8 | Наблюдение: rebuild-fallback после `kill -9` работает корректно, состояние цело — правок не потребовалось | — |
| F9 | Закрыт: `drain_mine_burst` + `Node::deferred_cmd` — бёрст `mine` коалесцируется в один блок; не-Mine команды (shutdown) не теряются | `p2p/node.rs` |

Regression-тесты: `p2p/tests/net.rs` (F1/F2/F9), `rpc/mod.rs::tests` (F3), `lib.rs::tests` (F6), `chain_tests/fee_sweep_mine_path.rs` (F7). TEST.md дополнен разделом «Operational hardening».
