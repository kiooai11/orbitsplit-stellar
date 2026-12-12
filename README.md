# OrbitSplit — escrow + split payments on Stellar

**Lock funds once, pay many people atomically.**

OrbitSplit is a Soroban smart contract that turns one locked payment into a
fan-out: the payer names recipients and their percentage shares up front, the
full amount is pulled into escrow immediately, and every milestone release is
split across all recipients **in a single Stellar transaction**. Nobody can be
paid "later", nobody can be quietly skipped, and whatever is never released
becomes refundable after a deadline — funds can never get stuck.

## Who it's for

- **Remittances that fan out to a household.** A worker abroad sends one
  payment; 60% lands with their mother, 30% covers a sibling's school fees,
  10% goes to a savings pot. Today that is three separate transfers and three
  chances to fat-finger an address. With OrbitSplit it is one escrow and one
  release.
- **Freelancer payouts with slices.** Client locks the project budget;
  each milestone release pays the freelancer 85%, the platform 10%, and a
  tax/withholding pot 5% — atomically, with an on-chain record of every split.
- **Agent payments.** 2026 put wallets in agents' hands (x402, MPP). An AI
  agent hiring a team — researcher, writer, reviewer — should pay the team,
  not one address and a prayer. OrbitSplit is the payout primitive for that.

## How it works

| Function | What it does |
|---|---|
| `init(admin)` | One-time setup. Escrow creation is permissionless. |
| `create_escrow(payer, token, recipients, total, deadline)` | Validates shares sum to exactly 10,000 bps (max 20 recipients), pulls `total` of any Stellar Asset Contract token from the payer into the contract, returns an escrow id. |
| `release(id, amount)` | Payer-only milestone release. Splits `amount` by basis points across all recipients in one transaction; rounding dust goes to the last recipient so totals match exactly. |
| `release_all(id)` | Releases everything still locked. |
| `refund(id)` | After the deadline, returns unreleased funds to the payer. Permissionless to call; funds only ever go back to the payer. |
| `get_escrow(id)` / `escrow_count()` | Read state. |

Events (`created`, `released`, `refunded`) are emitted for indexers and UIs.
Escrow entries live in persistent storage with TTL bumps on every write.

## Live on Stellar testnet

- **Contract ID:** `CAAZA6IUR6RTSR22X4U3F7DM2BOCC3ANSTCMMNOYT6SP7RXSYTNRR5F5`
- **Explorer:** https://stellar.expert/explorer/testnet/contract/CAAZA6IUR6RTSR22X4U3F7DM2BOCC3ANSTCMMNOYT6SP7RXSYTNRR5F5
- **Demo escrow:** 100 XLM locked at 60/30/10, released in two milestones
  (40 XLM, then the remaining 60 XLM). Transaction hashes are recorded in
  [`deployment.json`](./deployment.json).

## How to run

Prerequisites: Rust (stable) with the `wasm32v1-none` target, Node 18+.

```bash
# 1. Run the contract tests (4 tests: milestone split, refund after
#    deadline, invalid shares / over-release rejection, rounding dust)
cargo test -p orbitsplit

# 2. Build the contract WASM
rustup target add wasm32v1-none
cargo build -p orbitsplit --target wasm32v1-none --release

# 3. Run the full testnet demo: creates friendbot-funded accounts, deploys
#    a fresh contract, locks 100 XLM at 60/30/10, releases it in two
#    milestones, prints every tx hash, writes deployment.json
npm install
npm run demo

# 4. (Optional) view escrows in the browser
npm run serve   # then open http://localhost:4173
```

To reuse an existing deployment instead of deploying a new one:
`CONTRACT_ID=C... npm run demo`.

No environment variables or secrets are required. The demo only ever touches
Stellar **testnet** with throwaway friendbot accounts.

## Project layout

```
contracts/orbitsplit/src/lib.rs   Soroban contract + unit tests
scripts/demo.mjs                  End-to-end testnet demo (deploy → escrow → releases)
web/index.html                    Read-only live escrow viewer (Soroban RPC)
deployment.json                   Contract ID + tx hashes from the recorded demo run
```

## What's finished, what's not

Finished and verified on testnet: escrow creation with up-front funding,
basis-point split releases (partial + full), deadline refunds, events,
unit tests, demo script, live viewer.

Not yet: a wallet-connected creation UI (the viewer is read-only; creation
runs through the demo script), mainnet deployment, and recurring/scheduled
releases. The contract is token-agnostic (any SAC token), but the demo uses
native XLM.

## License

MIT
