import { mkdir, readFile, rename, stat, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { levelImage } from "./key-image.mjs";
import "./settings.js";

const { display, locale, normalizeSettings } = globalThis.SpmDeckSettings;

const argument = (name) => {
  const index = process.argv.indexOf(name);
  return index < 0 ? undefined : process.argv[index + 1];
};
const port = Number(argument("-port"));
const registerEvent = argument("-registerEvent");
const pluginUUID = argument("-pluginUUID");
const local = process.env.LOCALAPPDATA;
if (!Number.isInteger(port) || port < 1 || port > 65535 || !registerEvent || !pluginUUID || !local) {
  throw new Error("Start this plugin from Stream Deck on Windows.");
}

const folder = join(local, "SPM", "stream-deck");
const request = join(folder, "request.json");
const telemetry = join(folder, "telemetry.json");
const requestDraft = join(folder, `request-${process.pid}.tmp`);
const language = locale(JSON.parse(argument("-info") ?? "{}").application?.language);
const socket = new WebSocket(`ws://127.0.0.1:${port}`);
const actions = new Map();
let nextRequest = 0;
let refreshRunning = false;
let refreshAgain = false;

function send(message) {
  if (socket.readyState === WebSocket.OPEN) {
    socket.send(JSON.stringify(message));
  }
}

async function snapshot() {
  try {
    if ((await stat(telemetry)).size > 8192) return null;
    const data = JSON.parse(await readFile(telemetry, "utf8"));
    const age = Date.now() - data.updatedAt;
    return data.version === 1 && Number.isFinite(age) && age >= -2000 && age <= 28_000
      ? data
      : null;
  } catch {
    return null;
  }
}

async function refresh(force = false) {
  if (force) nextRequest = 0;
  if (refreshRunning) {
    refreshAgain ||= force;
    return;
  }
  if (actions.size === 0 && !force) return;
  refreshRunning = true;
  try {
    if (Date.now() >= nextRequest) {
      nextRequest = Date.now() + 5_000;
      const devices = [...new Set([...actions.values()].map(({ settings }) => settings.device))];
      await mkdir(folder, { recursive: true });
      await writeFile(requestDraft, JSON.stringify({
        version: 1,
        updatedAt: Date.now(),
        devices,
        refresh: force,
      }), "utf8");
      await rename(requestDraft, request);
    }
    const data = await snapshot();
    for (const [context, action] of actions) {
      const { title, style, meter } = display(data, action.settings, language);
      const image = meter ? levelImage(meter) : `imgs/key-${style}.png`;
      if (title !== action.title) {
        send({ event: "setTitle", context, payload: { title, target: 0 } });
        action.title = title;
      }
      if (image !== action.image) {
        send({ event: "setImage", context, payload: { image, target: 0 } });
        action.image = image;
      }
    }
  } catch (error) {
    console.error("Could not update SPM telemetry", error.code ?? error.name);
  } finally {
    refreshRunning = false;
    if (refreshAgain) {
      refreshAgain = false;
      void refresh(true);
    }
  }
}

socket.addEventListener("open", () => send({ event: registerEvent, uuid: pluginUUID }));
socket.addEventListener("message", ({ data }) => {
  let message;
  try {
    message = JSON.parse(String(data));
  } catch {
    return;
  }
  if (!message || typeof message.context !== "string") return;
  const { event, context, payload } = message;
  if (event === "willAppear" || (event === "didReceiveSettings" && actions.has(context))) {
    actions.set(context, { settings: normalizeSettings(payload?.settings) });
    void refresh(true);
  } else if (event === "willDisappear") {
    if (actions.delete(context)) void refresh(true);
  } else if (event === "keyUp" && actions.has(context)) {
    void refresh(true);
  }
});
const timer = setInterval(() => void refresh(), 1500);
socket.addEventListener("close", () => clearInterval(timer));
