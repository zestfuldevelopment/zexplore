import { Flag, SLOT, SLOT_NAME } from "./keys";
import { twice } from "./transform";
import type { Transform } from "./transform";

export type Slots = { [SLOT]?: number };

export interface Target {
  readonly [Flag.Skip]?: boolean;
}

export class Marked {
  readonly [Flag.Raw] = true;
}

export const filled: Slots = { [SLOT]: 1 };

export const names = { [SLOT_NAME]: "a" };

export function read(slots: Slots): number | undefined {
  return slots[SLOT];
}

export function apply(change: Transform, value: number): number {
  return change(value);
}

export function four(): number {
  return apply(twice, 2);
}
