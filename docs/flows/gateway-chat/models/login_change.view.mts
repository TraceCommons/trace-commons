export const title = "Switching the NEAR AI login";
const sheets: Record<string, string> = { hidden: "Settings", confirm: "Confirm the switch", moving: "Switching", done: "Switched", closed: "Sheet closed" };
export const state = ({ s }: any) => {
  let t = sheets[s.sheet];
  if (s.sheet === "closed" && s.call !== "none") t += ", switch still running";
  if (s.serverLogin !== s.deviceLogin && s.call === "none") t += ", account moved but this computer has the old login";
  if (s.refused) t += ", wrong-account message shown";
  return t;
};
export const step = (a: string) => (a === "Done" ? null : words(a));

// YouOpenChatB -> "you open chat B"
const words = (a: string) =>
  a.replace(/([A-Z])/g, " $1").trim().toLowerCase()
    .replace(/\bchat ([ab])\b/g, (_, c) => `chat ${c.toUpperCase()}`)
    .replace(/\bmac\b/g, "Mac").replace(/\bwindows\b/g, "Windows").replace(/\bgateway\b/g, "Gateway")
    .replace(/\bin chat$/, "in Chat").replace(/\b(open|quit) chat$/, "$1 Chat");
