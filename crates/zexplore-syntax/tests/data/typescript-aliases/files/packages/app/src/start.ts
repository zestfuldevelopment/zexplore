import { load } from "@app/load";
import { format } from "@demo/built";

export function start(text: string): string {
  return format(load(text));
}
