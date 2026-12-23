export const Flags = { IS_REF: 'a' } as const;
export interface Meta { name: string }
export class Box {
  [Flags.IS_REF](x: number): void;
  [Flags.IS_REF](x: string): void;
  [Flags.IS_REF](x: unknown): void { this.go(); }
  go(): void {}
}
export const { name }: Meta = () => 1;
