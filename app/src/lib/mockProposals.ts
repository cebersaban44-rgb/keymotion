// Browser preview: what an agent proposes for the keys, as the backend would
// hand it over (`?proposal=3|letters|macro|24|other|expired`). Loaded only there.

import type { AgentKeyChange } from "../bindings/AgentKeyChange";
import type { AgentProposalNow } from "../bindings/AgentProposalNow";
import { activeKeyboard } from "./store";

const media = (key: string, usage: number): AgentKeyChange => ({ key, layer: "base", job: { kind: "action", action: { kind: "media", usage } } });
const key = (id: string, modifiers: number, code: number, layer: AgentKeyChange["layer"] = "base"): AgentKeyChange => ({
  key: id,
  layer,
  job: { kind: "action", action: { kind: "key", modifiers, code } },
});
const p = (modifiers: number, code: number) => ({ modifiers, code });

const plays = (id: string, name: string, presses: { modifiers: number; code: number }[], layer: AgentKeyChange["layer"] = "base"): AgentKeyChange => ({
  key: id,
  layer,
  job: { kind: "macro", name, presses },
});
const codes = (...all: number[]) => all.map((c) => p(0, c));

const SETS: Record<string, AgentKeyChange[]> = {
  "3": [media("kp5", 0xcd), media("kp4", 0xb6), media("kp6", 0xb5)],
  letters: [key("a", 0, 0x39), media("enter", 0xcd), key("f9", 3, 0x10), key("f10", 0, 0x29, "fn")],
  macro: [
    { key: "f9", layer: "base", job: { kind: "macro", name: "Yorum satırı", presses: [p(1, 0x0e), p(1, 0x06)] } },
    { key: "f10", layer: "fn", job: { kind: "macro", name: "Testleri çalıştır", presses: [p(1, 0x35), ...[0x11, 0x13, 0x10, 0x2c, 0x17, 0x08, 0x16, 0x17].map((c) => p(0, c)), p(0, 0x28)] } },
    media("kp-plus", 0xe2),
  ],
  // As many as one can have, macros too.
  "24": [
    key("f1", 1, 0x38),
    plays("f2", "Testleri çalıştır", [p(1, 0x35), ...codes(0x11, 0x13, 0x10, 0x2c, 0x17, 0x08, 0x16, 0x17, 0x28)]),
    plays("f3", "Kurulum", [p(8, 0x15), ...codes(0x1a, 0x17, 0x28), p(0, 0x2b), ...codes(0x06, 0x10, 0x07, 0x28, 0x0a, 0x0c, 0x17, 0x2c, 0x13, 0x18, 0x16, 0x0b, 0x28)]),
    plays("f4", "Ayarlar", [p(8, 0x1b), ...codes(0x11)], "fn"),
    plays("f5", "Onayla", [p(0, 0x2b), p(0, 0x2b), p(0, 0x2c)]),
    media("f6", 0x223),
    media("f7", 0x192),
    media("f8", 0x18a),
    key("f9", 3, 0x10),
    key("f10", 4, 0x3d),
    key("f11", 8, 0x0f),
    key("f12", 1, 0x1a),
    media("kp1", 0xb6),
    media("kp2", 0xcd),
    media("kp3", 0xb5),
    media("kp4", 0xea),
    media("kp5", 0xe2),
    media("kp6", 0xe9),
    key("kp7", 1, 0x06),
    key("kp8", 1, 0x19),
    key("kp9", 1, 0x1d),
    key("a", 0, 0x39),
    key("delete", 0, 0x4a),
    key("kp0", 0, 0x29, "fn"),
  ],
};

export async function mockProposal(): Promise<AgentProposalNow> {
  const which = new URLSearchParams(location.search).get("proposal");
  if (!which) return { waiting: null, ended: null };
  if (which === "expired") return { waiting: null, ended: "expired" };
  // The keyboard comes a moment later.
  for (let i = 0; i < 40 && !activeKeyboard(); i++) await new Promise((r) => setTimeout(r, 50));
  const kb = activeKeyboard();
  const other = which === "other";
  const waiting = {
    id: "k1",
    agent: which === "macro" ? "codex" : "claude-code",
    atMs: Date.now(),
    recordId: other ? "another" : (kb?.recordId ?? ""),
    model: other ? "AJAZZ AK820" : (kb?.modelName ?? ""),
    changes: SETS[which] ?? SETS["3"]!,
  };
  return { waiting, ended: null };
}
