export class Box {
  private held = 1;

  get value(): number {
    return this.held;
  }

  set value(next: number) {
    this.held = next;
  }

  grow(): void {
    this.value = this.value + 1;
  }
}

export function growAll(items: Box[]): void {
  for (const item of items) {
    item.grow();
  }
}
