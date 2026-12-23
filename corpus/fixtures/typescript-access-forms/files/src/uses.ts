import * as config from "./config";

export async function load(text: string): Promise<number> {
  const loaded = await import("./legacy");
  return loaded.parseConfig(text);
}

export function read(text: string): number {
  return config["parseConfig"](text) + config.parseConfig([text]);
}

export function runPlugin(plugin: any, text: string): number {
  return plugin.parseConfigLine(text);
}
