import { AppWindow, CircleHelp, FileText, Folder, Globe, TextCursorInput, Timer, type LucideIcon } from "lucide-react";
import type { ActionJob } from "../../bindings/ActionJob";
import { useAppIcon, useProgramIcon } from "../../lib/icons";

const ICONS: Record<ActionJob["kind"], LucideIcon> = { app: AppWindow, path: FileText, web: Globe, text: TextCursorInput, focus: Timer };

/** What a key opens, as a picture: the program's own icon, or one for the
 *  kind. `job` null: not known on this computer. */
export function ActionIcon({ job, size }: { job: ActionJob | null; size: number }) {
  const app = useAppIcon(job?.kind === "app" ? job.id : null);
  const file = useProgramIcon(job?.kind === "path" && /\.exe$/i.test(job.path) ? job.path : null);
  const url = app ?? file;
  if (url) return <img src={url} alt="" width={size} height={size} className="km-appicon" />;
  const Icon = !job ? CircleHelp : job.kind === "path" && job.folder ? Folder : ICONS[job.kind];
  return <Icon aria-hidden size={size} strokeWidth={1.8} />;
}
