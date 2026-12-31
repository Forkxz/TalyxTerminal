import assert from "node:assert/strict";
import path from "node:path";
import { test } from "node:test";
import { nativeChartCommand } from "./nativeChart";

test("native Chart executable and origin are fixed; session absent from command line", () => {
  const input = { workspaceId: "w", chartId: "chart-1", sessionId: "session-123", executable: "/tmp/not-allowed", host: "https://example.com" };
  const command = nativeChartCommand("/trusted", 8000, input, "linux");
  assert.equal(command.executable, path.join("/trusted", "crates", "talyx_chart_native", "target", "release", "talyx-chart-native"));
  assert.deepEqual(command.args, ["--live", "http://127.0.0.1:8000", "w", "chart-1"]);
  assert.equal(command.session, "session-123");
  assert.ok(!command.args.includes(command.session));
  assert.ok(nativeChartCommand("/trusted", 8000, input, "win32").executable.endsWith(".exe"));
});
test("native Chart rejects missing and malformed identifiers", () => {
  for (const input of [null, {}, {workspaceId: "w",chartId: "--flag",sessionId: "s\n"}, {workspaceId: "w",chartId: "c/../../",sessionId: "s"}]) {
    assert.throws(() => nativeChartCommand("/trusted",8000,input));
  }
  assert.throws(() => nativeChartCommand("/trusted",0,{workspaceId:"w",chartId:"c",sessionId:"s"}));
});
