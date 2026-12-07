// What the AI access cards copy for an installed copy (argus-app
// automation/protocol.rs `AccessStatus`, src-gpui settings/ai.rs): the
// instruction in the page's language, the client's configuration and the
// command line. The home page's setup cell shows the same text; a plain module,
// so the server can read it too.
export const aiProgram = "C:\\Program Files\\Argus\\argus.exe";
export const aiArgs = "--mcp";
// settings.json `ai.prompt.text`; the demo dictionaries map it to each language's.
export const aiPromptTemplate =
  "请将 Argus 添加为本机的 MCP 服务器（名称 argus，传输方式 stdio，命令 `{program}`，参数 `{args}`），写入当前 AI 客户端的 MCP 配置，并说明如何重新加载使其生效。";
const fill = (template: string) => template.replace("{program}", () => aiProgram).replace("{args}", () => aiArgs);
export const aiPrompt = fill(aiPromptTemplate);
export const aiConfig = JSON.stringify({ mcpServers: { argus: { command: aiProgram, args: [aiArgs] } } }, null, 2);
export const aiCommand = `"${aiProgram}" ${aiArgs}`;
// The instruction as a language's demo dictionary words it, with the path filled in.
export const aiPromptIn = (patterns: [string, string][]) =>
  fill(patterns.find(([from]) => from === aiPromptTemplate)?.[1] ?? aiPromptTemplate);
