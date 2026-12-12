// OrbitSplit end-to-end demo on Stellar testnet.
//
// What it does, start to finish, with throwaway testnet accounts:
//   1. Creates + funds (friendbot) a payer and three recipient accounts.
//   2. Uploads the OrbitSplit WASM and deploys a fresh contract instance
//      (skipped if CONTRACT_ID env var is set — reuses that deployment).
//   3. init(admin)
//   4. create_escrow: lock 100 XLM, split 60% / 30% / 10%.
//   5. release(40 XLM)  — milestone 1, split atomically 24 / 12 / 4.
//   6. release_all()    — milestone 2, remaining 60 XLM split 36 / 18 / 6.
//   7. Prints every tx hash + final balances, and writes deployment.json.
//
// Run:  npm install && npm run demo
// Needs: contracts/orbitsplit built to WASM first (see README), or set
//        CONTRACT_ID to an already-deployed instance.

import { readFileSync, writeFileSync, existsSync } from "node:fs";
import {
  Keypair,
  Networks,
  TransactionBuilder,
  Operation,
  Asset,
  Address,
  nativeToScVal,
  scValToNative,
  rpc,
  xdr,
} from "@stellar/stellar-sdk";

const RPC_URL = "https://soroban-testnet.stellar.org";
const FRIENDBOT = "https://friendbot.stellar.org";
const PASSPHRASE = Networks.TESTNET;
const server = new rpc.Server(RPC_URL);
const XLM = 10_000_000n; // stroops per XLM (7 decimals)

const log = (...a) => console.log(...a);
const explorerTx = (h) => `https://stellar.expert/explorer/testnet/tx/${h}`;

async function fund(kp) {
  const res = await fetch(`${FRIENDBOT}?addr=${kp.publicKey()}`);
  if (!res.ok) throw new Error(`friendbot failed for ${kp.publicKey()}: ${res.status}`);
}

async function sendTx(sourceKp, op) {
  const account = await server.getAccount(sourceKp.publicKey());
  const tx = new TransactionBuilder(account, {
    fee: "1000000",
    networkPassphrase: PASSPHRASE,
  })
    .addOperation(op)
    .setTimeout(120)
    .build();
  const prepared = await server.prepareTransaction(tx);
  prepared.sign(sourceKp);
  const sent = await server.sendTransaction(prepared);
  if (sent.status === "ERROR") {
    throw new Error(`send failed: ${JSON.stringify(sent.errorResult)}`);
  }
  let got = await server.getTransaction(sent.hash);
  for (let i = 0; i < 30 && got.status === "NOT_FOUND"; i++) {
    await new Promise((r) => setTimeout(r, 2000));
    got = await server.getTransaction(sent.hash);
  }
  if (got.status !== "SUCCESS") {
    throw new Error(`tx ${sent.hash} status ${got.status}`);
  }
  return { hash: sent.hash, returnValue: got.returnValue };
}

function invoke(contractId, method, args) {
  return Operation.invokeContractFunction({
    contract: contractId,
    function: method,
    args,
  });
}

async function deploy(deployerKp) {
  const wasmPath = new URL(
    "../target/wasm32v1-none/release/orbitsplit.wasm",
    import.meta.url
  );
  if (!existsSync(wasmPath)) {
    throw new Error(
      "WASM not found. Build it first: cargo build -p orbitsplit --target wasm32v1-none --release"
    );
  }
  const wasm = readFileSync(wasmPath);
  log(`Uploading WASM (${wasm.length} bytes)…`);
  const upload = await sendTx(
    deployerKp,
    Operation.uploadContractWasm({ wasm })
  );
  const wasmHash = scValToNative(upload.returnValue);
  log(`  upload tx: ${explorerTx(upload.hash)}`);

  const salt = Buffer.alloc(32);
  crypto.getRandomValues(salt);
  const create = await sendTx(
    deployerKp,
    Operation.createCustomContract({
      address: new Address(deployerKp.publicKey()),
      wasmHash,
      salt,
    })
  );
  const contractId = Address.fromScVal(create.returnValue).toString();
  log(`  deploy tx: ${explorerTx(create.hash)}`);
  log(`  contract:  ${contractId}`);
  return { contractId, uploadTx: upload.hash, deployTx: create.hash };
}

async function main() {
  const payer = Keypair.random();
  const recipients = [
    { name: "Household (mother)", kp: Keypair.random(), bps: 6000 },
    { name: "Sibling (school fees)", kp: Keypair.random(), bps: 3000 },
    { name: "Savings pot", kp: Keypair.random(), bps: 1000 },
  ];

  log("Funding testnet accounts via friendbot…");
  await fund(payer);
  for (const r of recipients) await fund(r.kp);
  log(`  payer: ${payer.publicKey()}`);
  for (const r of recipients) log(`  ${r.name}: ${r.kp.publicKey()} (${r.bps / 100}%)`);

  let contractId = process.env.CONTRACT_ID;
  let deployInfo = {};
  if (!contractId) {
    ({ contractId, ...deployInfo } = await deploy(payer));
    const init = await sendTx(
      payer,
      invoke(contractId, "init", [new Address(payer.publicKey()).toScVal()])
    );
    log(`init tx: ${explorerTx(init.hash)}`);
    deployInfo.initTx = init.hash;
  } else {
    log(`Reusing contract ${contractId}`);
  }

  const nativeSac = Asset.native().contractId(PASSPHRASE);
  const deadline = Math.floor(Date.now() / 1000) + 7 * 24 * 3600;
  const recipientVals = recipients.map((r) =>
    xdr.ScVal.scvMap([
      new xdr.ScMapEntry({
        key: xdr.ScVal.scvSymbol("address"),
        val: new Address(r.kp.publicKey()).toScVal(),
      }),
      new xdr.ScMapEntry({
        key: xdr.ScVal.scvSymbol("bps"),
        val: nativeToScVal(r.bps, { type: "u32" }),
      }),
    ])
  );

  log("\nCreating escrow: lock 100 XLM, split 60/30/10, deadline +7d…");
  const create = await sendTx(
    payer,
    invoke(contractId, "create_escrow", [
      new Address(payer.publicKey()).toScVal(),
      new Address(nativeSac).toScVal(),
      xdr.ScVal.scvVec(recipientVals),
      nativeToScVal(100n * XLM, { type: "i128" }),
      nativeToScVal(deadline, { type: "u64" }),
    ])
  );
  const escrowId = scValToNative(create.returnValue);
  log(`  escrow #${escrowId} created: ${explorerTx(create.hash)}`);

  log("\nMilestone 1: release 40 XLM (splits 24 / 12 / 4 atomically)…");
  const rel1 = await sendTx(
    payer,
    invoke(contractId, "release", [
      nativeToScVal(escrowId, { type: "u64" }),
      nativeToScVal(40n * XLM, { type: "i128" }),
    ])
  );
  log(`  ${explorerTx(rel1.hash)}`);

  log("\nMilestone 2: release_all (remaining 60 XLM → 36 / 18 / 6)…");
  const rel2 = await sendTx(
    payer,
    invoke(contractId, "release_all", [
      nativeToScVal(escrowId, { type: "u64" }),
    ])
  );
  log(`  ${explorerTx(rel2.hash)}`);

  log("\nFinal balances (XLM, includes 10,000 friendbot grant):");
  for (const r of recipients) {
    const acct = await server.getAccount(r.kp.publicKey());
    // Horizon-style balance not on RPC account; read via SAC balance call.
    const bal = await readTokenBalance(nativeSac, r.kp.publicKey());
    log(`  ${r.name}: ${Number(bal) / 1e7} XLM (received ${r.bps / 100}% of 100)`);
    void acct;
  }

  const out = {
    network: "testnet",
    contractId,
    escrowId: String(escrowId),
    payer: payer.publicKey(),
    recipients: recipients.map((r) => ({
      name: r.name,
      address: r.kp.publicKey(),
      bps: r.bps,
    })),
    txs: {
      ...deployInfo,
      createEscrow: create.hash,
      releaseMilestone1: rel1.hash,
      releaseAll: rel2.hash,
    },
    ranAt: new Date().toISOString(),
  };
  writeFileSync(new URL("../deployment.json", import.meta.url), JSON.stringify(out, null, 2));
  log("\nWrote deployment.json");
}

async function readTokenBalance(tokenId, address) {
  const source = await server.getAccount(address);
  const tx = new TransactionBuilder(source, {
    fee: "100",
    networkPassphrase: PASSPHRASE,
  })
    .addOperation(invoke(tokenId, "balance", [new Address(address).toScVal()]))
    .setTimeout(60)
    .build();
  const sim = await server.simulateTransaction(tx);
  return scValToNative(sim.result.retval);
}

main().catch((e) => {
  console.error(e);
  process.exit(1);
});
