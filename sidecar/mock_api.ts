// A stand-in for the Claude API, for index.test.ts: answers `/v1/messages` with scripted
// replies, so the real sidecar and the real Claude Code run without Claude.

import { createServer, type Server, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";

export type Reply =
  | { text: string }
  /** Writes `text` if given, then calls a tool. */
  | { tool: string; input: object; text?: string }
  /** Writes `words` over and over until the client hangs up. */
  | { endless: string };

export type Request = {
  /** What the request was authorised with. The credential itself is never kept. */
  auth: "login" | "api key" | "none" | "unknown";
  body: {
    model: string;
    system: { text: string }[];
    tools: { name: string }[];
    messages: { role: string; content: unknown }[];
  };
};

/** The login the sidecar under test is given. Not a real one. */
export const LOGIN = "test-login";

export class MockApi {
  /** The answers to come, in order. With none left, Claude says "ok". */
  readonly replies: Reply[] = [];
  /** While set, every turn's request fails with this. Claude Code retries some errors. */
  failure: { status: number; message: string } | null = null;
  /** The requests of the session's turns, in order. */
  readonly requests: Request[] = [];
  private readonly server: Server;

  private constructor() {
    this.server = createServer(async (request, response) => {
      let text = "";
      for await (const chunk of request) text += chunk;
      const body = text ? JSON.parse(text) : {};
      // Claude Code also makes small requests of its own. Only a turn offers tools.
      if (!request.url?.startsWith("/v1/messages") || !body.tools?.length) {
        response.writeHead(404, { "content-type": "application/json" }).end("{}");
        return;
      }
      const { authorization, "x-api-key": key } = request.headers;
      this.requests.push({
        auth: key ? "api key" : !authorization ? "none" : authorization === `Bearer ${LOGIN}` ? "login" : "unknown",
        body,
      });
      if (this.failure) {
        const { status, message } = this.failure;
        response.writeHead(status, { "content-type": "application/json" });
        response.end(JSON.stringify({ type: "error", error: { type: "api_error", message } }));
        return;
      }
      await answer(response, body.model, this.replies.shift() ?? { text: "ok" });
    });
  }

  static async start(): Promise<MockApi> {
    const api = new MockApi();
    await new Promise<void>((resolve) => api.server.listen(0, "127.0.0.1", resolve));
    return api;
  }

  get url() {
    return `http://127.0.0.1:${(this.server.address() as AddressInfo).port}`;
  }

  /** Everything the last request told Claude, as one string to search. */
  get lastPrompt() {
    return JSON.stringify(this.requests.at(-1)?.body);
  }

  close() {
    this.server.close();
    this.server.closeAllConnections();
  }
}

async function answer(response: ServerResponse, model: string, reply: Reply) {
  const send = (type: string, data: object = {}) =>
    response.write(`event: ${type}\ndata: ${JSON.stringify({ type, ...data })}\n\n`);
  const block = (index: number, content_block: object, delta: object) => {
    send("content_block_start", { index, content_block });
    send("content_block_delta", { index, delta });
    send("content_block_stop", { index });
  };
  const textBlock = { type: "text", text: "" };

  response.writeHead(200, { "content-type": "text/event-stream" });
  send("message_start", {
    message: {
      id: `msg_${crypto.randomUUID()}`,
      type: "message",
      role: "assistant",
      model,
      content: [],
      stop_reason: null,
      stop_sequence: null,
      usage: { input_tokens: 1, output_tokens: 1 },
    },
  });
  if ("endless" in reply) {
    send("content_block_start", { index: 0, content_block: textBlock });
    while (!response.destroyed) {
      send("content_block_delta", { index: 0, delta: { type: "text_delta", text: reply.endless } });
      await new Promise((resolve) => setTimeout(resolve, 20));
    }
    return;
  }
  let index = 0;
  if (reply.text) block(index++, textBlock, { type: "text_delta", text: reply.text });
  if ("tool" in reply) {
    const call = { type: "tool_use", id: `toolu_${crypto.randomUUID()}`, name: reply.tool, input: {} };
    block(index, call, { type: "input_json_delta", partial_json: JSON.stringify(reply.input) });
  }
  const stop_reason = "tool" in reply ? "tool_use" : "end_turn";
  send("message_delta", { delta: { stop_reason, stop_sequence: null }, usage: { output_tokens: 1 } });
  send("message_stop");
  response.end();
}
