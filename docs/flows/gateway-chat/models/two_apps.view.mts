export const title = "The Gateway and Chat side by side";
const setup: Record<string, string> = { new: "not set up", welcome: "setup at Welcome", toolsAnswered: "setup past Tools", done: "set up" };
export const state = ({ s }: any) => {
  const p: string[] = [];
  p.push(s.gateway ? `Gateway open, ${setup[s.setup]}` : `Gateway closed, ${setup[s.setup]}`);
  p.push(s.chat ? "Chat open" : "Chat closed");
  if (s.host !== "none") p.push(`${s.host} runs the service`);
  if (s.startedOver) p.push("setup answers lost");
  if (s.askedAgain) p.push("asked for folders again");
  if (s.signIn !== "none") p.push(({ browser: "signing in in the browser", signedIn: "signed in", lost: "sign-in lost" } as any)[s.signIn]);
  if (s.reply !== "none") p.push(`reply ${s.reply}`);
  if (s.temp !== "none") p.push(`temporary chat ${s.temp}`);
  return p.join(", ");
};
export const step = (a: string) => words(a);

// YouOpenChatB -> "you open chat B"
const words = (a: string) =>
  a.replace(/([A-Z])/g, " $1").trim().toLowerCase()
    .replace(/\bchat ([ab])\b/g, (_, c) => `chat ${c.toUpperCase()}`)
    .replace(/\bmac\b/g, "Mac").replace(/\bwindows\b/g, "Windows").replace(/\bgateway\b/g, "Gateway")
    .replace(/\bin chat$/, "in Chat").replace(/\b(open|quit) chat$/, "$1 Chat");
