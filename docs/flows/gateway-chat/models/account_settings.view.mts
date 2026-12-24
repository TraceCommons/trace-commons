export const title = "Settings and History across an account change";
export const state = ({ s }: any) => {
  const parts = [s.account === "None" ? "Setting up again" : `${s.account} account`];
  if (s.settings !== "closed") parts.push(`Settings shows ${s.settings}, training box ${s.box ? "on" : "off"}`);
  if (s.draft !== "none") parts.push(`unsaved profile edit from the ${s.draft} account`);
  if (s.historyOpen) parts.push(`History shows ${s.history}`);
  if (s.granted) parts.push(`training granted${s.chose ? "" : ", not chosen"}`);
  if (s.published !== "none") parts.push(`${s.published} profile published`);
  return parts.join("; ");
};
export const step = (a: string) => words(a);

// YouOpenChatB -> "you open chat B"
const words = (a: string) =>
  a.replace(/([A-Z])/g, " $1").trim().toLowerCase()
    .replace(/\bchat ([ab])\b/g, (_, c) => `chat ${c.toUpperCase()}`)
    .replace(/\bmac\b/g, "Mac").replace(/\bwindows\b/g, "Windows").replace(/\bgateway\b/g, "Gateway")
    .replace(/\bin chat$/, "in Chat").replace(/\b(open|quit) chat$/, "$1 Chat");
