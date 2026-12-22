# Synthetic two-file projects, shared by failures.sh and platform.sh. Source me.
put() { mkdir -p "$(dirname "$1")" && printf '%b' "$2" > "$1"; }

sources() { # <lang> <dir>
  case $1 in
    rust)
      put "$2/Cargo.toml" '[package]\nname = "p"\nversion = "0.0.0"\nedition = "2024"\n'
      put "$2/src/lib.rs" 'mod a;\npub fn caller() { a::callee() }\n'
      put "$2/src/a.rs" 'pub fn callee() {}\n' ;;
    typescript)
      put "$2/package.json" '{"name":"p","version":"0.0.0"}\n'
      put "$2/tsconfig.json" '{"compilerOptions":{"strict":true},"include":["src"]}\n'
      put "$2/src/lib.ts" 'import { callee } from "./a";\nexport function caller() { callee(); }\n'
      put "$2/src/a.ts" 'export function callee() {}\n' ;;
    python)
      put "$2/lib.py" 'from a import callee\n\ndef caller():\n    callee()\n'
      put "$2/a.py" 'def callee():\n    pass\n' ;;
  esac
}
