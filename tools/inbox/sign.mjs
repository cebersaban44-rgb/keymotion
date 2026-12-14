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
// Both documents are signed with the same key, so the signed text says which
// one it is: "kind" is written from --name ("inbox" or "recognition"), and the
// app refuses a document of the other kind, of none, or holding the other
// kind's fields. A recognition table taken for the notice list would
// otherwise lift every pause.
//
// The private key: %USERPROFILE%\.keymotion\inbox-signing-key.pem. Keep a
// copy in a password manager; without it no new document can be signed
// (the app then keeps the last one it took).

import { createPrivateKey, createPublicKey, generateKeyPairSync, sign } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const KEY = join(homedir(), ".keymotion", "inbox-signing-key.pem");

// The fields each kind may hold. The app (remote.rs, recognition.rs) refuses
// a document holding the other kind's fields (`OTHER`), and leaves out any
// field it doesn't know, so a later version can add one. Signing refuses
// unknown fields all the same: a misspelt "pause" would otherwise be signed,
// and left out by every app.
export const FIELDS = {
  inbox: ["v", "kind", "issued", "minVersion", "pause"],
  recognition: ["v", "kind", "issued", "usb", "codes", "makers"],
};
const OTHER = { inbox: "recognition", recognition: "inbox" };

/** The text to sign for `doc` as a document of kind `name`, or an Error
 *  saying why it can't be signed. `now` (ms) is for the "issued" check. */
export function prepare(doc, name, now = Date.now()) {
  if (!Object.hasOwn(FIELDS, name)) throw new Error('--name is "inbox" (the default) or "recognition".');
  if (doc === null || typeof doc !== "object" || Array.isArray(doc)) throw new Error("The document is not a JSON object.");
  if (doc.v !== 1 || typeof doc.issued !== "string" || Number.isNaN(Date.parse(doc.issued))) {
    throw new Error('The document needs "v": 1 and an ISO "issued" time.');
  }
  // The app never takes a document older than the one it has: a date in
  // the future would lock every later document out.
  if (Date.parse(doc.issued) > now + 3600_000) throw new Error('"issued" is in the future; use the current time.');
  if (Object.hasOwn(doc, "kind") && doc.kind !== name) {
    throw new Error(`The document says "kind": ${JSON.stringify(doc.kind)}, but it is signed as "${name}" (--name).`);
  }
  const foreign = Object.keys(doc).filter((k) => FIELDS[OTHER[name]].includes(k) && !FIELDS[name].includes(k));
  if (foreign.length) {
    throw new Error(`The ${name} document can't hold ${foreign.join(", ")}: that belongs in the ${OTHER[name]} document.`);
  }
  const unknown = Object.keys(doc).filter((k) => !FIELDS[name].includes(k));
  if (unknown.length) throw new Error(`Unknown field ${unknown.join(", ")}; a misspelling? The app would leave it out.`);
  const { v, kind: _, issued, ...rest } = doc;
  return JSON.stringify({ v, kind: name, issued, ...rest });
}

function publicKeyOf(pem) {
  return createPublicKey(createPrivateKey(pem)).export({ type: "spki", format: "der" }).toString("base64");
}

function main(argv) {
  const [cmd, file, ...rest] = argv;
  const nameAt = rest.indexOf("--name");
  const docName = nameAt >= 0 ? rest[nameAt + 1] : "inbox";
  if (!Object.hasOwn(FIELDS, docName)) {
    console.error('--name is "inbox" (the default) or "recognition".');
    process.exit(1);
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
    let body;
    try {
      body = prepare(JSON.parse(readFileSync(file, "utf8")), docName);
    } catch (e) {
      console.error(e.message);
      process.exit(1);
    }
    const sig = sign("sha256", Buffer.from(body), { key: createPrivateKey(readFileSync(KEY, "utf8")), dsaEncoding: "ieee-p1363" }).toString("base64");
    const q = (s) => `'${s.replace(/'/g, "''")}'`;
    console.log(
      `INSERT INTO public_docs (name, body, sig, updated_at) VALUES (${q(docName)}, ${q(body)}, ${q(sig)}, ${q(new Date().toISOString())}) ` +
        `ON CONFLICT (name) DO UPDATE SET body = excluded.body, sig = excluded.sig, updated_at = excluded.updated_at;`,
    );
  } else {
    console.error("Usage: sign.mjs keygen | pubkey | sign <doc.json> [--name inbox|recognition]");
    process.exit(2);
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) main(process.argv.slice(2));
