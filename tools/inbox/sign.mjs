#!/usr/bin/env node
// The signed document everyone's Keymotion downloads (plan Konu 2.5a, C2):
// kill switches that pause one feature's writes, and the lowest version
// still supported. It can only turn things off; nothing in it can turn a
// write on. Signed here, offline, with an ECDSA P-256 key that never leaves
// this computer; the app checks the signature with the public key built
// into it (app/src-tauri/src/remote.rs) and never takes an older document.
//
//   node tools/inbox/sign.mjs keygen          make the key (once), print the public key
//   node tools/inbox/sign.mjs pubkey          print the public key again
//   node tools/inbox/sign.mjs sign doc.json   print the SQL that publishes doc.json
//   node tools/inbox/sign.mjs sign table.json --name recognition
//                                          the same for a newer "What AJAZZ says" table
//                                          (crates/kb-devices/recognition.toml's fields as JSON,
//                                          with "v": 1 and "issued"; recognition only)
//
// The private key: %USERPROFILE%\.keymotion\inbox-signing-key.pem. Keep a
// copy in a password manager; without it no new document can be signed
// (the app then keeps the last one it took).

import { createPrivateKey, createPublicKey, generateKeyPairSync, sign } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";

const KEY = join(homedir(), ".keymotion", "inbox-signing-key.pem");
const [cmd, file, ...rest] = process.argv.slice(2);
const nameAt = rest.indexOf("--name");
const docName = nameAt >= 0 ? rest[nameAt + 1] : "inbox";
if (!["inbox", "recognition"].includes(docName)) {
  console.error('--name is "inbox" (the default) or "recognition".');
  process.exit(1);
}

function publicKeyOf(pem) {
  return createPublicKey(createPrivateKey(pem)).export({ type: "spki", format: "der" }).toString("base64");
}

if (cmd === "keygen") {
  if (existsSync(KEY)) {
    console.error(`A key is already there (${KEY}); not replacing it.`);
    process.exit(1);
  }
  const { privateKey } = generateKeyPairSync("ec", { namedCurve: "P-256" });
  mkdirSync(join(homedir(), ".keymotion"), { recursive: true });
  writeFileSync(KEY, privateKey.export({ type: "pkcs8", format: "pem" }), { mode: 0o600, flag: "wx" });
  console.log(`Key saved to ${KEY}`);
  console.log(`Public key (SPKI, base64): ${publicKeyOf(readFileSync(KEY, "utf8"))}`);
} else if (cmd === "pubkey") {
  console.log(publicKeyOf(readFileSync(KEY, "utf8")));
} else if (cmd === "sign" && file) {
  const doc = JSON.parse(readFileSync(file, "utf8"));
  if (doc.v !== 1 || typeof doc.issued !== "string" || Number.isNaN(Date.parse(doc.issued))) {
    console.error('The document needs "v": 1 and an ISO "issued" time.');
    process.exit(1);
  }
  // The app never takes a document older than the one it has: a date in
  // the future would lock every later document out.
  if (Date.parse(doc.issued) > Date.now() + 3600_000) {
    console.error('"issued" is in the future; use the current time.');
    process.exit(1);
  }
  const body = JSON.stringify(doc);
  const sig = sign("sha256", Buffer.from(body), { key: createPrivateKey(readFileSync(KEY, "utf8")), dsaEncoding: "ieee-p1363" }).toString("base64");
  const q = (s) => `'${s.replace(/'/g, "''")}'`;
  console.log(
    `INSERT INTO public_docs (name, body, sig, updated_at) VALUES (${q(docName)}, ${q(body)}, ${q(sig)}, ${q(new Date().toISOString())}) ` +
      `ON CONFLICT (name) DO UPDATE SET body = excluded.body, sig = excluded.sig, updated_at = excluded.updated_at;`,
  );
} else {
  console.error("Usage: sign.mjs keygen | pubkey | sign <doc.json>");
  process.exit(2);
}
