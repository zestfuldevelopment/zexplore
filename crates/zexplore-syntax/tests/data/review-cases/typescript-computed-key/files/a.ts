export enum Flags { IS_REF = 'a', IS_RAW = 'b' }
export enum Other { IS_REF = 'c' }
export class Box {
  readonly [Flags.IS_REF] = true
  [Other.IS_REF]() {}
}
export type Shape = { [Flags.IS_RAW]: string }
export const used = { [Other.IS_REF]() {} }
