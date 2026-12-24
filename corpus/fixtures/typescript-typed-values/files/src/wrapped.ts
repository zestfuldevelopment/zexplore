import { twice } from "./transform";
import type { Transform } from "./transform";

function traced(change: Transform): Transform {
  return change;
}

export let current: Transform = (value) => twice(value);

export const wrapped = traced((value) => twice(value) + 1);

export function reset(): void {
  current = twice;
}
