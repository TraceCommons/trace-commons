export const title = "Undo after Submit all";
const says: Record<string, string> = { nothing: "", allBack: "says Undone", alreadyGone: "says already gone out", counts: "says how many of each", unknown: "says it could not check", closed: "card closes, no message" };
export const state = ({ s }: any) => {
  const n = (x: any) => Number(x);
  const p = [({ ready: "Folder", card: "Undo card", undoing: "Undoing", ended: "Undo card gone" } as any)[s.phase]];
  if (s.heldTrace) p.push("one trace held for review");
  if (n(s.uploaded)) p.push(`${n(s.uploaded)} sent`);
  if (n(s.recalled)) p.push(`${n(s.recalled)} recalled`);
  if (n(s.approved)) p.push(`${n(s.approved)} waiting to send`);
  if (says[s.says]) p.push(says[s.says]);
  return p.join(", ");
};
export const step = (a: string) => (a === "Done" ? null : words(a));

// YouOpenChatB -> "you open chat B"
const words = (a: string) =>
  a.replace(/([A-Z])/g, " $1").trim().toLowerCase()
    .replace(/\bchat ([ab])\b/g, (_, c) => `chat ${c.toUpperCase()}`)
    .replace(/\bmac\b/g, "Mac").replace(/\bwindows\b/g, "Windows").replace(/\bgateway\b/g, "Gateway")
    .replace(/\bin chat$/, "in Chat").replace(/\b(open|quit) chat$/, "$1 Chat");
