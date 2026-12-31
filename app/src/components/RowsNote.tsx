// One line for a one-hand keyboard or a number pad: the page names keys that
// this keyboard has only some of, or none (lib/keyRows.ts).

import type { GeometryInfo } from "../bindings/GeometryInfo";
import { useT } from "../lib/i18n";
import { rowsHere } from "../lib/keyRows";

export function RowsNote({ geometry }: { geometry: GeometryInfo | null }) {
  const t = useT();
  const here = rowsHere(geometry);
  if (here === "all") return null;
  return (
    <p className="max-w-[80ch] text-[12px] text-ink-2" data-rows-note={here}>
      {t(here === "some" ? "kb.rows.some" : "kb.rows.none")}
    </p>
  );
}
