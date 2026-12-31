import path from "node:path";
import fs from "node:fs";
import { spawn, type ChildProcess } from "node:child_process";

/** Only the fixed locally built Chart executable is launchable. No renderer-supplied path, shell, or origin. */
export function nativeChartCommand(installRoot: string, backendPort: number, input: unknown, platform = process.platform): {
  executable: string; args: string[]; session: string;
} {
  if (!Number.isInteger(backendPort) || backendPort < 1 || backendPort > 65535) throw new Error("Invalid local Host port");
  if (!input || typeof input !== "object") throw new Error("Native Chart needs an open chart");
  const values = input as Record<string, unknown>;
  const id = (key: string): string => {
    const value = values[key];
    if (typeof value !== "string" || !/^[A-Za-z0-9_.:-]{1,128}$/.test(value)) {
      throw new Error("Native Chart needs a valid chart, workspace, and window session");
    }
    return value;
  };
  const workspace = id("workspaceId");
  const chart = id("chartId");
  const session = id("sessionId");
  const name = platform === "win32" ? "talyx-chart-native.exe" : "talyx-chart-native";
  return {
    executable: path.join(installRoot, "crates", "talyx_chart_native", "target", "release", name),
    args: ["--live", `http://127.0.0.1:${backendPort}`, workspace, chart],
    session,
  };
}

export async function launchNativeChart(installRoot: string, backendPort: number, input: unknown): Promise<ChildProcess> {
  const command = nativeChartCommand(installRoot, backendPort, input);
  if (!fs.existsSync(command.executable)) {
    throw new Error("Build the native Chart first: cargo build --release --locked --manifest-path crates/talyx_chart_native/Cargo.toml");
  }
  // The session is inherited only by this fixed child process, never passed through argv or returned to the renderer.
  const child = spawn(command.executable, command.args, {
    cwd: installRoot, shell: false, stdio: "ignore",
    env: { ...process.env, TALYX_WINDOW_SESSION: command.session },
  });
  await new Promise<void>((resolve, reject) => {
    child.once("spawn", resolve);
    child.once("error", () => reject(new Error("The native Chart window could not be launched")));
  });
  return child;
}
