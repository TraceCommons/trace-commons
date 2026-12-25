export const title = "Which chat gets it";
const name = (c: string) => (c === "New" ? "New chat" : c === "C" ? "The sent new chat" : `Chat ${c}`);
export const state = (v: any) => {
  let s = `${name(v.screen)} on screen`;
  if (v.active !== v.screen) s += `, messages go to ${name(v.active)}`;
  if (v.collectCall !== "none") s += ", collect request out";
  if (v.toolCall) s += ", tool request out";
  if (v.composer) s += ", next send collects";
  if (v.newTools && !v.choseTools) s += ", old tools kept";
  if (v.fileShown) s += ", file attached";
  if (v.fileParked) s += ", file in unsent chat";
  if (v.last.made) s += `; sent to ${name(v.last.target)}${v.last.collected ? ", collected" : ""}${v.last.file ? ", with file" : ""}${v.last.tools ? ", with tools" : ""}`;
  return s;
};
export const step = (a: string) => (a === "Done" ? null : words(a));

// YouOpenChatB -> "you open chat B"
const words = (a: string) =>
  a.replace(/([A-Z])/g, " $1").trim().toLowerCase()
    .replace(/\bchat ([ab])\b/g, (_, c) => `chat ${c.toUpperCase()}`)
    .replace(/\bmac\b/g, "Mac").replace(/\bwindows\b/g, "Windows").replace(/\bgateway\b/g, "Gateway")
    .replace(/\bin chat$/, "in Chat").replace(/\b(open|quit) chat$/, "$1 Chat");
