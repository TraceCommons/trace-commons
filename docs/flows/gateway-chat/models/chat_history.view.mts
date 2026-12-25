export const title = "A saved chat";
const shown: Record<string, string> = { whole: "all of it shown", cutShort: "part missing, not said", blankReply: "finished reply blank" };
export const state = ({ s }: any) => {
  const p = [s.window ? `Chat open, ${shown[s.shown]}` : "Chat window closed"];
  if (s.long && s.otherHosts) p.push("long chat, other app runs the service");
  if (s.stream !== "none") p.push(s.stream === "regenerate" ? "regenerating" : "reply being written");
  if (s.first !== "old") p.push(`first reply ${s.first === "gone" ? "deleted" : "replaced"}`);
  if (s.second === "gone") p.push("later messages deleted");
  return p.join(", ");
};
export const step = (a: string) => words(a);

// YouOpenChatB -> "you open chat B"
const words = (a: string) =>
  a.replace(/([A-Z])/g, " $1").trim().toLowerCase()
    .replace(/\bchat ([ab])\b/g, (_, c) => `chat ${c.toUpperCase()}`)
    .replace(/\bmac\b/g, "Mac").replace(/\bwindows\b/g, "Windows").replace(/\bgateway\b/g, "Gateway")
    .replace(/\bin chat$/, "in Chat").replace(/\b(open|quit) chat$/, "$1 Chat");
