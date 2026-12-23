import { geometry, layout } from "./geometry";
import { Shape, Side, Square } from "./shapes";

export function total(square: Square): number {
  return geometry.area(2) + layout.area(3) + square.area();
}

export function isLeft(side: Side): boolean {
  return side === Side.Left;
}

export function make(): Shape {
  return Shape.create();
}

export function measure(thing: any): number {
  return thing.area();
}
