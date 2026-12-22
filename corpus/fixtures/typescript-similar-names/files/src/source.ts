export interface Source {
  read(): string;
}

export class FileSource implements Source {
  read(): string {
    return "file";
  }
}

export class MemorySource implements Source {
  read(): string {
    return "memory";
  }
}

export function readAny(source: Source): string {
  return source.read();
}

export function readMemory(): string {
  return new MemorySource().read();
}
