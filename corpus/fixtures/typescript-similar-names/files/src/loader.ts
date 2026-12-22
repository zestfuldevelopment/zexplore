import * as config from "./config";
import { parseConfig, parseLegacyConfig } from "./index";
import * as legacy from "./legacy";

const handlers: Record<string, (text: string) => number> = {
  current: parseConfig,
  old: legacy.parseConfig,
};

export function load(text: string): number {
  return parseConfig(text);
}

export function reload(text: string): number {
  return config.parseConfig(text);
}

export function start(text: string): number {
  return load(text) + reload(text);
}

export function migrate(text: string): number {
  return parseLegacyConfig(text);
}

export function shadowed(text: string): number {
  const parseConfig = (value: string): number => value.length;
  return parseConfig(text);
}

export function loadAll(lines: string[]): number[] {
  return lines.map(legacy.parseConfig);
}

export function runNamed(name: string, text: string): number {
  return handlers[name](text);
}

export function runPlugin(plugin: any, text: string): number {
  return plugin.parseConfig(text);
}
