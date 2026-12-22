import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { GlmAcpAgent } from "../dist/protocol/agent.js";

// Keep the run independent of the machine's home directory and environment.
process.env.HOME = mkdtempSync(join(tmpdir(), "home-"));
process.env.XDG_CONFIG_HOME = process.env.HOME;

function connection(permissionRequests) {
  return {
    signal: new AbortController().signal,
    async sessionUpdate() {},
    async requestPermission(params) {
      permissionRequests.push(params);
      return { outcome: { outcome: "selected", optionId: "allow" } };
    },
    async readTextFile() {
      throw new Error("unexpected read");
    },
    async writeTextFile() {
      throw new Error("unexpected write");
    },
  };
}

/** Run one prompt. The stub model requests `toolCall` once, then finishes. */
async function run(disabled, toolCall) {
  if (disabled === undefined) delete process.env.ACP_GLM_DISABLED_TOOLS;
  else process.env.ACP_GLM_DISABLED_TOOLS = disabled;

  const calls = [];
  const permissionRequests = [];
  const glm = {
    async *streamChat(messages, _signal, options) {
      calls.push({ messages: structuredClone(messages), tools: options?.tools });
      if (calls.length === 1 && toolCall) {
        yield { toolCall: { id: "call-1", ...toolCall } };
        yield { done: true, stopReason: "tool_calls" };
        return;
      }
      yield { text: "done" };
      yield { done: true, stopReason: "stop" };
    },
  };
  const agent = new GlmAcpAgent(connection(permissionRequests), {
    glm,
    sessionStore: null,
    visionClient: null,
  });
  const cwd = mkdtempSync(join(tmpdir(), "work-"));
  const { sessionId } = await agent.newSession({ cwd, mcpServers: [] });
  await agent.prompt({ sessionId, prompt: [{ type: "text", text: "go" }] });

  const offered = calls[0].tools.map((tool) => tool.function.name);
  const system = calls[0].messages.find((message) => message.role === "system").content;
  const line = system.split("\n").find((text) => text.startsWith("Available tools:"));
  const listed = line.slice("Available tools:".length).split(",").map((name) => name.trim());
  const result = calls[1]?.messages.find((message) => message.role === "tool");
  return { offered, listed, result, permissionRequests, cwd };
}

const commandCall = {
  name: "run_command",
  arguments: JSON.stringify({ command: "echo ran > marker.txt" }),
};

test("without the variable every tool stays available", async () => {
  const { offered, listed } = await run(undefined);
  for (const name of ["read_file", "write_file", "run_command", "web_search"]) {
    assert.ok(offered.includes(name), name);
    assert.ok(listed.includes(name), name);
  }
});

test("disabled tools are not offered or listed", async () => {
  const { offered, listed } = await run(" run_command , web_search,, no_such_tool ");
  for (const name of ["run_command", "web_search"]) {
    assert.ok(!offered.includes(name), `${name} offered`);
    assert.ok(!listed.includes(name), `${name} listed`);
  }
  for (const name of ["read_file", "write_file", "edit_file", "web_reader"]) {
    assert.ok(offered.includes(name), name);
    assert.ok(listed.includes(name), name);
  }
});

test("a call to a disabled tool is refused without running", async () => {
  const { existsSync } = await import("node:fs");
  const { result, permissionRequests, cwd } = await run("run_command", commandCall);
  assert.equal(permissionRequests.length, 0);
  assert.equal(existsSync(join(cwd, "marker.txt")), false);
  assert.ok(result, "the model receives a tool result");
  assert.match(result.content, /run_command/);
  assert.match(result.content, /disabled/i);
});

test("the same call still runs when the tool is enabled", async () => {
  const { existsSync } = await import("node:fs");
  const { permissionRequests, cwd } = await run("web_search", commandCall);
  assert.equal(permissionRequests.length, 1);
  assert.equal(existsSync(join(cwd, "marker.txt")), true);
});
