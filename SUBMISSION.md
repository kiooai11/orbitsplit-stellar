# DoraHacks submission draft — Stellar Hacks: Full Orbit

Submit window: opens 14 Dec 2026, closes 29 Dec 2026 20:00 UTC (30 Dec 03:00 WIB).
Do NOT submit before 14 Dec. Fill CAAZA6IUR6RTSR22X4U3F7DM2BOCC3ANSTCMMNOYT6SP7RXSYTNRR5F5 / https://github.com/kiooai11/orbitsplit-stellar after deploy + push.

---

## Project name
OrbitSplit

## Tagline
Lock funds once, pay many people atomically — escrow + split payments on Stellar.

## Description

Stellar moved $18.5B in a single month this year, and almost all of it is
one-to-one: one sender, one receiver. But real money fans out. A remittance
splits across a household. A freelancer payout splits between the freelancer,
the platform, and a tax pot. An AI agent with a wallet (2026's x402/MPP track)
hiring a team needs to pay the team, not one address.

OrbitSplit is a Soroban escrow contract built for that fan-out:

- `create_escrow` — the payer names up to 20 recipients with basis-point
  shares (must sum to exactly 100%) and a deadline. The full amount is pulled
  into the contract immediately. An escrow that isn't funded is just a
  promise, and promises are what this replaces.
- `release(amount)` — milestone tranches, split across every recipient
  atomically in a single transaction. Nobody gets paid "later", nobody gets
  quietly skipped, and rounding dust goes to the last recipient so totals
  match to the stroop.
- `refund()` — after the deadline, unreleased funds return to the payer.
  Permissionless to call; funds only ever go back to the payer. Nothing can
  get stuck.

It is token-agnostic (any Stellar Asset Contract token — XLM, USDC, EURC…),
emits events for indexers, and keeps escrow state in persistent storage with
TTL management.

**Verified live on Stellar testnet:** contract `CAAZA6IUR6RTSR22X4U3F7DM2BOCC3ANSTCMMNOYT6SP7RXSYTNRR5F5`. The recorded
demo locks 100 XLM at 60/30/10 (household / school fees / savings) and
releases it in two milestones — 40 XLM splitting 24/12/4, then the remaining
60 XLM splitting 36/18/6. All transaction hashes are in `deployment.json` in
the repo, and the web viewer reads escrow state straight from Soroban RPC.

**Honest status:** contract, tests (4 passing), demo script, and read-only
viewer are finished. A wallet-connected creation UI and mainnet deployment
are next; creation currently runs through the one-command demo script.

## Links
- Repo: https://github.com/kiooai11/orbitsplit-stellar
- Contract (testnet): https://stellar.expert/explorer/testnet/contract/CAAZA6IUR6RTSR22X4U3F7DM2BOCC3ANSTCMMNOYT6SP7RXSYTNRR5F5
- Demo video: demo.mp4 in repo (24s); upload to YouTube/Loom if the form requires a link

## How to run (for judges)
```
cargo test -p orbitsplit
cargo build -p orbitsplit --target wasm32v1-none --release
npm install && npm run demo
```
The demo creates friendbot-funded testnet accounts, deploys a fresh contract,
locks 100 XLM at 60/30/10, releases two milestones, and prints every tx hash.
No secrets or env vars needed. Testnet only.

## Track / category
Payments (open theme — "anything on Stellar").
