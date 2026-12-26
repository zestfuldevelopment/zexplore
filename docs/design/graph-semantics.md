# Graph semantics and ground-truth labels

[Architecture](../architecture.md) · [Requirements](../requirements.md) · [Verification matrix](../verification-matrix.md)

This document fixes what a definition, a reference, a call and an unresolved edge mean. A labeller, an indexer and a grader all use it. It supports EXP-COV-001 and EXP-PLAT-001 in ZE-M0 and defines the terms behind EXP-ACC-001 to EXP-ACC-004, EXP-COV-002 and EXP-COV-003.

The schemas are in [`corpus/schema`](../../corpus/schema) and the first fixtures in [`corpus/fixtures`](../../corpus/fixtures).

## Two separate questions

A **label** says what is true of the source. A **tool's edge** says what the tool concluded and how it found out. They use different fields, because a person reading source cannot produce compiler evidence and a tool cannot define its own ground truth.

| Side | Field | Values |
| --- | --- | --- |
| Label | `resolution` | `exact`, `dispatch`, `external`, `unresolvable` |
| Label | `requires` | `syntax`, `types`, `expansion`, `runtime` |
| Tool | evidence class | `compiler_confirmed`, `syntactic`, `inferred`, `unresolved` |

## Snapshots and positions

A snapshot is a set of files with fixed bytes. Everything below is relative to one snapshot. Code outside it is not considered, so "no callers" means no callers in the snapshot.

**Closed world.** The same limit applies to values. It decides which candidates a label lists for a parameter:

1. If calls in the snapshot supply the parameter, its values are the ones they pass. If a call passes on a value that is itself unknown, apply these rules to that value.
2. If no call in the snapshot supplies it, its values are:
   - instances of every concrete type the snapshot defines, **even if nothing creates one**
   - other objects the snapshot's code creates, including instances it adds members to
   - the snapshot's modules, in languages where a module is a value
   - functions the snapshot uses as values

A declared type keeps only the values compatible with it. A receiver without a type, or typed `any`, keeps every value that has the member being used. Strings and numbers are never limited this way: a parameter used as a key can hold anything.

Objects that outside code could assemble are not considered. For example, a caller elsewhere could pass `{ parseConfig: load }` to `runPlugin`, and the label does not list `load`.

| Example | Values | Candidates |
| --- | --- | --- |
| Rust `run(parser, …)` | Rule 1: `run_legacy` and `run_line` each pass a function | Those two functions |
| Rust and TypeScript `read_any` / `readAny` | Rule 2, declared type `Source` | `read` of `FileSource`, which nothing creates, and of `MemorySource` |
| Python `read_any` | Rule 2, no type, member `read` | The same two methods |
| TypeScript `runPlugin` | Rule 2, `any`, member `parseConfig` | The function each module exports under that name |
| Python `call` in `plugins.py` | Rule 2, no type, member `run` | Both functions that `build` may store there |

- **Path.** Relative, separated by `/`, spelled exactly as stored.
- **Line.** One plus the number of `0x0A` bytes before the position. A carriage return belongs to the line it ends.
- **Column.** One plus the number of bytes since the start of the line. Columns count UTF-8 bytes, not characters or UTF-16 units. Convert SCIP and language-server positions before comparing.
- **Lines.** A line break at the end of a file does not begin another line. An empty file has one line. Only the file's own module is there, so nothing else can be cited in it.
- **Extent.** The inclusive first and last line of a definition. It includes decorators, attributes and overload signatures and excludes comments above them. For a symbol with several declarations it is the block at the symbol's own place, with every declaration that directly precedes or follows it. "Directly" means that only blank lines, comments or decorators stand between them. A declaration that stands apart has its own lines in `declarations` and does not lengthen the extent.
- **Tree digest.** SHA-256 over one line per file, `<file sha256>  <path>\n`, sorted by the UTF-8 bytes of the path. [What it covers](#what-the-tree-digest-covers) is below.

### What the tree digest covers

| Case | Rule |
| --- | --- |
| Git source | Every regular file in the pinned commit, hashed from blob bytes. A checkout may have converted line endings. Uncommitted, untracked and ignored files do not count. |
| Embedded fixture | Every regular file under the source root, whether or not Git tracks it. A symlink there is an error. |
| Symlinks and submodules in a Git source | Not hashed. The manifest lists each path in `excluded`, without the link target or submodule commit. **Two trees that differ only in those have the same digest.** |
| File modes and empty directories | Not covered. Windows does not keep the executable bit. |
| Paths | UTF-8 without newlines. Others are not supported. |

**Working trees use another rule.** This one covers pinned commits and fixtures only. [Snapshot identity](../architecture.md#snapshot-identity) defines the rule for a tree with uncommitted or untracked files. It hashes the bytes on disk, covers link targets and submodule commits, and carries a version. The two digests are never compared with each other.

## Symbols

A symbol is one definition in one snapshot. Its label ID is `<path>#<qualified name>`, for example `src/legacy.rs#parse_config`. Names are joined with `.`. A Rust trait method names its implementation, as in `src/source.rs#<FileSource as Source>.read`. A path followed by an empty name, `src/legacy.rs#`, is the file's module and owns top-level code.

Two definitions with the same qualified name in one file get `~2`, `~3` and so on in source order. This covers conditional compilation and Python redefinition. [Which one a use means](#several-definitions-with-one-name) depends on what the source shows.

**Match a tool's definition to a label by the position of its name, never by the ID string.** Tools spell identities differently.

| Case | Rule |
| --- | --- |
| Same name in two modules | Two symbols. |
| Overloads that share one body (TypeScript, Python `typing.overload`) | One symbol at the implementation. The signatures are listed in `declarations`, and a match on any of them counts. |
| Overloads with separate bodies (Swift, Kotlin) | One symbol each. |
| Getter and setter of one property: `get value()` and `set value(n)` in TypeScript, `@property` with `@value.setter` or `@value.deleter` in Python | One symbol, a `method`, at the first of them. The others are listed in `declarations`, and a match on any of them counts. Reading and assigning the property are both `references` to it, not `calls`. In TypeScript a static property and one of the instance are two symbols. |
| TypeScript declarations of one name that [merge](#typescript-types-and-values) | One symbol. The others are listed in `declarations`, and a match on any of them counts. |
| TypeScript type and value of one name that do not merge, such as `interface Config` and `function Config` | [Two symbols](#typescript-types-and-values). |
| Re-export or import alias | Not a symbol. It is another name for the same symbol. |
| Decorated definition | One symbol: the function as written. A use of the name refers to it even if the decorator returns a wrapper. |
| Definition produced by a macro | A symbol at the token that supplies its name, with `requires: expansion`. |
| Checked-in generated file | Ordinary symbols. The manifest gives the file the role `generated`. |
| Generated file that is absent | Not in the snapshot. Uses of it are `external`. |
| TypeScript `const` in a module whose value is directly an arrow function or a function expression, `const f = (x) => …` | One symbol, a `function`. The code inside belongs to it. The written type of the variable belongs to the module. A `let` or `var` stays a variable, because it can get another value. With `const f = memo((x) => …)`, `f` is a constant, because it is what `memo` returns. The code inside such a wrapped function belongs to the function around it, or to the module. |
| TypeScript class or function without a name, as in `export default class { … }` | Not a symbol. An import of it is linked to no symbol, and never to one that is declared inside it. What is declared inside has its own rules, and a member is named without the class, as in `src/app.ts#load`. |
| Named function, class or type inside a function | A symbol, as in `app/registry.py#traced.wrapper`. So is a Rust `const` or `static` there. |
| Constant in a Rust `impl` or trait, or in a TypeScript namespace | A symbol of kind `constant`. |
| Named module: a TypeScript namespace, or a Rust `mod` with its body in the same file | A symbol of kind `module`, at its name. Its members have it in their names, as in `geometry.area`. A `definitions` query returns it like any other symbol. |
| A file's own module, `src/legacy.rs#` | No token names it, so a `definitions` query does not return it. Its position is line 1, column 1. |
| TypeScript `declare module "x" { … }` | Not a symbol, because a string names it. Its members are symbols, without it in their names. |
| Several names bound at once in a module, as in `const { a, b } = x` or `a, b = 1, 2` | One symbol for each new name. With `{ a: b }` that is `b`. |
| Target of `for`, `with` or `except` in a Python module | Not a symbol. |
| Module variable that is assigned again | One symbol, at the first assignment. |
| Attribute in a Python class body, with or without a value | A `field`. This includes the members of an `Enum` class. |
| TypeScript property in a class or interface, or a constructor parameter with `public`, `private`, `protected` or `readonly` | A `field`. With a constant or an enum member as the key, as in `[SLOT]?: number`, no token names a field, so it defines none. The key refers to its own symbol. |
| Rust enum variant, TypeScript enum member | An `enum_member`. A named field of a Rust variant is a `field` of that variant, as in `Shape.Circle.radius`. |
| `self.x = …` in a Python method, with or without a type | Not a symbol. Several methods can assign it, so no single place defines it. |
| Method with a body in an object literal, `{ m() { … } }` | A `method`, named `o.m` if the object is the value of `o`. |
| Key with a value in an object literal, `{ m: f }` or `{ m: () => … }` | Not a symbol. |
| Member with a computed key, as in `[KEY]?: number` or `[Flag.Raw] = true` | Not a symbol, because no token is its name. The names in the key are ordinary uses, so `KEY`, `Flag` and `Raw` get edges, and an answer about one of them needs a record of that place to be `complete`. |
| Member of a class whose key is a written text, as `['load']() {}`, `['load'] = f` or the same with a template that nothing is filled into | The member `load`, as if written without brackets. `['constructor']() {}` is not the constructor to the language, yet it is a symbol of that name: beside `constructor() {}`, a use is open between `C.constructor` and `C.constructor~2`. |
| Locals and parameters | Not labelled. This includes a variable in a function that holds a closure, and the own name of a function expression. A local that hides a labelled name is a text match with the reason `local_binding`. |

## Edges

Each edge has a source symbol (`from`), a site and a target (`to`). The source is the innermost named function or method that contains the site. In `const twice: Transform = (value) => value * 2`, the function begins after the `=`, so the source of the use of `Transform` is the module, as in `const limit: Kind = 3`. Closures belong to the function around them. Top-level code belongs to the module. An annotation or a default value in a function's head belongs to that function, and a decorator to the code that runs the definition.

| Kind | Meaning |
| --- | --- |
| `calls` | The site invokes the target. Constructing a class is a call to the class. If a tool reports the constructor instead, map it to the class. Applying a decorator is a call by the code that runs the definition. Invoking a macro is a call to the macro. |
| `references` | The site names the target without calling it. Passing a function as a value is a reference. |
| `imports` | The site brings the target into a file. |
| `re_exports` | The site makes the target available under this module. In Python this applies to `__init__.py`. `export * from "./config"` and `from config import *` name no symbol, so they are no edge themselves. |
| `implements` | A type declares that it implements or extends another. |
| `overrides` | A method fulfils or replaces a method of a supertype. |

Containment is the `container` field and is not an edge. File dependencies and suggested tests are derived from these edges and are always reported separately from them (EXP-ACC-004). See [the rules for tests](#dependencies-impact-and-relevant-tests).

The site is the token that names the target. For a call whose callee has no name, such as `handlers[name](text)`, it is the first token of the callee expression.

**A use of a field is a `references` edge** where the source shows which declared field it is. That includes:

- `c.name`, read or assigned, where the type of `c` is declared or follows from the source
- a key in a Rust struct literal, or in a TypeScript object whose type is declared
- a field named in a pattern: `let Config { name } = c` in Rust, `const { name } = c` in TypeScript where the type of `c` is declared, and `case Config(name=n)` in Python
- a keyword argument that sets a field of a Python dataclass
- `self.x`, read or assigned, where the class body or a base class declares `x`

**One assignment can make every dataclass keyword of a repository `inferred`.** If any code assigns to `__new__` on an object that the source does not identify, as in `klass.__new__ = f`, any dataclass may be the one that it changes. The same holds for `__init__`, and for `dataclasses.dataclass`. The keyword still leads to the same field.

**One token can have several roles. Each role that names a labelled symbol gets an edge,** and a local gets none. Only a token without any such role can be a text match.

| Token | Edges |
| --- | --- |
| `{ name }` in a literal, where `name` is a symbol and the type is declared | One to the symbol and one to the field |
| `{ name }` in a literal, where `name` is a local and the type is declared | One to the field |
| `{ name }` in a pattern, where the type is declared | One to the field. The new name is a local, or at module level a symbol that is defined at this same token. |
| `handler` in `c.handler(text)`, where it is a declared field that holds a function | `references` to the field, and `calls` for the function that runs. That call is `unresolvable` with the reason `function_value`. |
| `handlers` in `handlers[name](text)`, where it is a constant and `name` is computed | `references` to the constant, and `calls` for the function that runs. That call is `unresolvable` with the reason `computed_name`. |

The last row is in the fixture `typescript-similar-names`, as edges `e19` and `e18`. In the row before it, the call stays `unresolvable` even if only one function is ever stored in the field, and `candidates` then lists that one.

A name in a comment, a string or a hidden local is a **text match**, never an edge (EXP-ACC-002). One exception: in TypeScript `config["parseConfig"]` means the same as `config.parseConfig`, so the name in the quotes is the site of an ordinary edge. It needs the same evidence as with a dot, so `types` wherever that does. With a variable as the key it stays a computed name. A key in a Python `[...]` stays a string.

### Resolution

| Value | Meaning |
| --- | --- |
| `exact` | The source fixes one target. |
| `dispatch` | The declared target is known and a subtype may run instead. `to` is the declared method and `candidates` lists the implementations. |
| `external` | The target is outside the snapshot. This is resolved, not unknown. |
| `unresolvable` | No single target follows from the source. `candidates` lists what the source shows it may reach. |

A `dispatch` label may also have an incomplete list, for example when an implementation is generated and absent. `candidates_complete` is true when the source shows that nothing else labelled can be reached. It is always false for evaluated code and for modules imported by a computed name.

### The file that a TypeScript import means

**One import can reach several files** (ZEXP-164, ZEXP-165, EXP-ACC-002, EXP-COV-002). The compiler may read declarations while Node loads code, or a platform may use a different entry. If two paths lead to the same source, it counts once. A file absent from the snapshot adds no candidate. A JavaScript file beside a declaration adds no symbol because JavaScript is not indexed.

Where several files remain possible, the usual link is at most `inferred`. A second edge at the same place stays unresolved, including for the file that got the link. For example, if the file that a folder's `types` names is missing and `main` names `two.js`, the compiler may load `index.ts` and Node the code from `two.ts`. A call of `load()` imported from the folder leaves both answers `partial`. Passing the namespace to a function can use either file without naming `load`. The module candidates follow that use, including through `export *`.

**Relative paths and paths from `paths` or `baseUrl`.** A path ending in `.`, `..` or `/` names a folder. Otherwise the compiler looks for `.ts`, `.tsx` and `.d.ts` before the folder. Files ending in `.mjs`, `.cjs` and `.jsx` are read as built from `.mts`, `.cts` and `.tsx`. A declaration beside a folder can leave the folder's runtime entry possible. The nearest `tsconfig.json` can give `moduleSuffixes`, also through `extends`. For each extension the compiler tries every configured suffix before moving to the next extension. With `[".web", ""]`, `m.ts` therefore wins over `m.web.tsx`. The first source found with those suffixes is considered alongside the ordinary path.

A folder's own `package.json` can name another file, even outside that folder. The resolver keeps the earlier link to a file beside the folder or to its index as a possibility. It also checks the type entry, substitutions from `typesVersions` across compiler versions, and the runtime and platform fields. A `main` of `.` can lead back to the file beside the folder. The resolver checks the entry as a file or an index without entering the manifest again. For example, `./two` does not imply `two.mts`, and `./two.mjs` does not imply `two.ts`.

**Several files for one package import.** The tentative link follows `paths` and `baseUrl` first. The resolver also checks a package's `exports`, including when it imports itself by name, and the nearest package's `imports` for a private name such as `#load`. For a matching entry the order is `source`, `types`, `import`, `default`, then the remaining conditions by name. For a package root the fields `types`, `typings`, `module`, `main`, `browser` and `react-native` follow. An entry under `dist`, `build`, `lib` or `out` is looked for under `src/` before the next entry is tried, so a guess from an earlier entry wins over a later entry that names a source file. Later entries still count as alternatives.

**Versioned types.** Without `exports`, a `typesVersions` redirect for `pkg/sub` can lead TypeScript to `pkg/v5/sub.ts` while a bundler loads `pkg/sub.ts` or the index of `pkg/sub/`. The ordinary path is checked even when a redirect or a `paths` mapping found a file. If it is missing, the resolver tries the same path under `src/`. At the package root the ordinary entry is `main`, falling back to the index if `main` is absent or cannot be found. With no declared type or main entry, TypeScript looks up `index` in `typesVersions`, so a rule for `.` alone does not redirect it.

**Not read** (ZE-M2):

- Platform suffixes known only to a bundler, such as `m.web.ts` or `m.native.ts` without `moduleSuffixes`.
- Object-valued platform fields, chains of private aliases, and conditions nested beyond the resolver's depth limit. Only string entries in the platform fields are followed.

### Several definitions with one name

A file can define `pick` and `pick~2`. **A use of `pick` is `exact` if, in every order in which the code as written can run, only one definition can be meant when the use runs.** If two or more can, it is `unresolvable`, and `candidates` lists all of them. This rule decides. The tables and examples below show common cases and are not complete.

- **`unresolvable` says something about the source, not about the labeller.** A labeller who cannot decide a case marks it as unsure, and it is settled like a difference between two labellers.
- **A tool that names one of several candidates as certain is wrong,** also when it happens to be the one that runs, because the source does not show that.
- **A tool may be more cautious than this rule.** If it leaves an `exact` use unresolved, it misses a reference but states nothing false.

#### Python names that are bound more than once

Here every statement counts that binds the name: `def`, `class`, an import, an assignment and `del`, also inside a function through `global`. A star import counts if it can bring the name. Overloads that share one body, and the getter and setter of one property, count as one binding. So this can concern a name with one definition or none. A variable that is only ever assigned stays [one symbol](#symbols), and its uses are not affected.

**A binding is unconditional** if it stands directly in the file or class body, outside `if`, `match`, `for`, `while`, `try` and `with`. Any condition can be true or false, and an exception can end a `try` or `with` block before the binding runs.

| Use | Meant |
| --- | --- |
| Outside functions, in the same file. The use itself may stand in an `if`, such as `if __name__ == "__main__":` | The last binding above it, if that one is unconditional. Not in a loop that binds the name again |
| In a function that stands below the last binding of the file | That binding, if it is unconditional |
| In a function that stands above a later binding | `unresolvable`, because the function can run before or after it |
| In another file, by an import or as `module.pick` | The last binding of the file, if it is unconditional and no chain of imports leads from that file back to the one with the use |
| A method or attribute that a class body binds more than once, used outside that body | The last binding in the class body, if it is unconditional |

If a function binds the name through `global`, only uses outside functions and above the first such function can still be `exact`. The rule above also decides what the table leaves out. In `if fast:` with `def pick` and a call below it in the same block, for example, the call means that `def`.

**What the use means follows from the binding:**

- **`def` or `class`:** that definition.
- **An import:** what the import names, if that is `exact` itself.
- **An assignment after a definition or import,** such as `pick = other`: the use is `unresolvable`, and `candidates` is incomplete unless the source shows what else the name can be. The assignment is not a symbol.

#### Definitions under Rust `#[cfg]` conditions

They are `unresolvable`, unless the conditions around the use imply the condition of one definition and rule out all the others. A call under `#[cfg(unix)]` is not enough for `#[cfg(target_os = "linux")]`, because macOS is also `unix`.

#### Names that the language tells apart

Not every `~2` is in doubt. These uses are `exact` by the ordinary rules of the language: functions of one name in two separate blocks, a Rust module and a function of one name, and Rust methods of one name in `impl` blocks for `Wrapper<u32>` and `Wrapper<String>` where the type of the receiver is known.

#### TypeScript types and values

**These merge into one symbol** if they are in the same file and the same scope:

| Declarations | The symbol stands at |
| --- | --- |
| A class with interfaces, namespaces or both | The class |
| A function or an enum with namespaces | The function or the first enum |
| Several interfaces, several enums or several namespaces | The first |

The members of all of them belong to that symbol.

**Everything else that TypeScript allows is separate symbols:** an interface or type alias beside a function, a variable or a namespace, and a variable beside a namespace that holds only types. A variable here is any `const`, `let` or `var`. The later ones get `~2` and `~3`. The place of a use shows which one it means, so the use is `exact`:

| Place | Means |
| --- | --- |
| A type: `x: Config`, `implements Config`, `interface A extends Config`, a type argument | The interface or type alias |
| A value: `Config()`, `new Config()`, `class A extends Config`, and all of what follows `typeof`, as in `typeof Config` and `typeof Config.Part` | The function or variable, or a namespace that holds values |
| Before a dot in a type without `typeof`, as in `x: Config.Part`, or in `import P = Config.Part` | The namespace |
| An import, export or re-export of the name, also with `type` | Each of them, with one edge for each |

If the one that is meant has merged with others, the target is their common symbol. A function that has merged with a namespace, for example, can still stand beside an interface of the same name.

**A `static` member and one of the objects never merge.** They are two symbols, also with one name, and what stands before the dot decides which one is meant:

| Before the dot | What has the name |
| --- | --- |
| The class itself: its name, or `this` in a static method, in the value of a static field or in a static block | A static member or what a namespace of the class exports. If the class has neither, the same of the class that it `extends`. |
| An object: `new Config()`, a value of the type `Config`, or `this` anywhere else in the class | A member that is not static, also of the classes above |
| `super` | The class that is extended, on the side where `super` stands |
| `this` in a computed key, as in `[this.name]() {}` | Neither. It is the `this` around the class. |

`this` in a static method can also be a class below, so a call or a read through it is a `dispatch` to what those have. A static field takes the name from a static method above it, and a call of it is `unresolvable` with the reason `function_value`. A class that is only implemented hands on no static member. If the source does not show which side a value is on, as with `Config | typeof Config`, there is no `exact` edge.

**`this` or `self` in a method can be an object of a class below,** at any depth and in any file. So a call, a read or a write of a member through it is a `dispatch` to the member that its class has and to those that the classes below have. This holds for fields and accessors as for methods. A TypeScript class that only implements another does not run its methods and does not count. In Python the member can also come from a class beside it, as with `class Both(Side, Up)`. Python looks through the bases in the order of the object's class. If a base outside the snapshot stands there before the class with the member, it may have the name too, and a call, a read or a write is `inferred`. In `class Mixed(External, Up)` it does, and in `class Mixed(Up, External)` it does not. A base that is written as an expression, as in `class Mixed(make_base(), Up)` or `class Mixed(*bases, Up)`, counts as such a base at its place. So does one that a variable holds, as with `Base = make_base()` or `registry[key]`. In `class Mixed(get().Up)`, in Python as in TypeScript, the base is not the class `Up` of the file. It is `unresolvable` with the reason `untyped_receiver`. `super()` follows the same rule for what comes after the class that it stands in. If a field takes the place of a method there, as with `make = target` in a class below, a call can run whatever the field holds. Its link to the method is `inferred` then, and it is a `dispatch` whose other targets are not all known, so the answer about `target` names the call. A member of a class that is named, as in `Up.make(x)`, is not affected. A TypeScript class below, or between the class and the one with the member, may also declare a member whose name is not written out, as `[key]() {}` or `['lo' + 'ad'] = f`. It may be any member, so a call or a read of a member of the class is then `inferred`. A number and a key such as `[Symbol.iterator]` are no such name, and a `static` one of these counts only for the static members. If nothing below has the name and no member there is written like that, the link is as certain as without subclasses. A call of what a field or accessor holds is `unresolvable` with the reason `function_value`, and the read in it is at most `inferred` if a class below has the name.

**A named TypeScript class and `super` can also reach a member whose name is computed.** The lookup starts at the named class or at the immediate base for `super`. It follows `extends` through the class that declares the written member. If any class along that chain declares a member with an unknown name on the same side (static or instance), the link to the written member is `inferred` and the answer is `partial`. For example, a `static [key]() {}` in `B` may be what runs in `B.load()` even when the written `static load` is also in `B`. In a class extending `B`, `super.load()` and `super['load']()` may reach an instance method `[key]() {}` in `B`.

**`this.load()` can dispatch to a computed member.** A matching computed method, getter or field can leave the written member only as an inferred target, including when both are declared in the same class. The receiver can be a subclass, and an instance field initialized by a base can cover a method on a nearer prototype. A literal constant or enum member proved to spell a different key preserves the written link's certainty. The resolver keeps both class-body orders open when it cannot prove which member runs.

**A Python receiver written as a union, such as `x: B | A`, may be of either class.** A use of a member has an `inferred` link to what the first class has under the name. Where another class of the union has another member of the name, there is a second edge too, `unresolvable` with the reason `ambiguous` and all of them as candidates, as for a name that two definitions can be meant by. So `references` lists the use under the first only, and neither answer is `complete`. A part of the union that is no class of the snapshot, or has no such member, adds nothing: with `A | str` the one link is to `A`.

**A write to a field of the class above, as in `self.val = 1`, is a use of that field** and no member of its own. The same write to a method replaces it, see [the evidence classes](#evidence-classes-for-tools), and to an accessor it runs the setter. Python's `cached_property` has no setter, so a write replaces it like a method.

**A base that the source does not show may be below any class of the snapshot in the same language** (ZEXP-126). Examples are `class Low(make_base())`, `const Mixed = mix(Up); class Low extends Mixed {}` and a class whose base is a parameter. If a class on such a base has another member of the name, a use of that name through `this`, `self`, `cls` or `super()` in any other class is `inferred`. If what it has is a field, a call is a `dispatch`. A base that the language declares, or that is imported from outside the snapshot, is below no class of it.

For a Python base such as `Annotated[A, 1]`, the name before the brackets can come from outside while the subscription supplies a base from the project. The inheritance lookup leaves that base open, including for a call through `super()`. The `Generic` and `Protocol` bases from `typing` or `typing_extensions` use their own external bases.

A TypeScript class written as a value, as in `const Low = class extends Up {}` or `(Base) => class extends Base {}`, counts in the same way below what it extends. It has no symbol of its own, so it is not listed as a target.

**This has a price that can surprise.** One class on an unknown base anywhere in the repository makes such uses less certain in all files of that language, also in classes that have nothing to do with it. It takes no more than a common method name, such as `clear` or `create`, on both sides. The target of the link stays the same, but a guess explains no [written place](#written-places). So an answer about any other symbol of that name is then `partial`, also about a function in a file that has nothing to do with either class. The engine doesn't work out what a function returns or what a variable holds, even if a reader can see it: with `def make_base(): return object`, a class on `make_base()` counts as one on an unknown base.

A subclass outside the snapshot does not count, because nothing in the source shows it. So a `syntactic` link through `this` or `self` says what the classes in the snapshot leave, and not what another project can add.

**A type or a call from outside the snapshot does not make a use `external`** (ZEXP-138). A type from a dependency says what a value offers, not that no class of the snapshot offers it: a `Base` can be a class that derives from it, an `Any` can be anything, and `extlib.make().load()` may run the project's `load`. So a use through such a value is `unresolvable` with the reason `untyped_receiver`. It is `external` in two cases:

- The written type is one of the language's own, such as `str`, `dict`, `Map` or `Date`, and in Python all that is written names it: `list[A]`, `str | None` and a type in quotes stay open. No class of the snapshot that has the member derives from it, or from a type whose values can be given there: `Map` for `ReadonlyMap`, and so for `Set` and `Array`, `int` for `float` and `complex`, `float` for `complex`, and `bytearray` for `bytes`. A name that the file declares or imports is no type of the language. Nor is a Python name in a file that may give it another meaning at run time: one that uses `globals`, `locals`, `vars`, `exec` or `builtins`, or `setattr` or `__dict__` where it can get hold of a module, or takes `*` from such a file, or a name that something assigns as a member, as `builtins.str = A` does. TypeScript's `string`, `number`, `boolean`, `bigint` and `symbol` are never enough: a script can give them members through a prototype. A class with a base that the source does not show, such as a class of a library, may derive from any of them.
- The value is what such a type's constructor or a builtin such as `len` gives, or in TypeScript what `new` makes.

A wrapper is not read through: a use on a value written as `Optional[A]`, `Annotated[A, …]`, `Readonly<A>`, `Partial<A>` or `Box<A>` stays open, never a use of a member of `A` and never outside the snapshot. In Rust so does every use on a value of `Box`, `Rc`, `Arc`, a guard, `Cow`, `Pin` or `ManuallyDrop`, since such a value also has the methods of what it holds, and on a value of any other type from outside that is given a type of the snapshot, as `ext::Guard<A>`. A Rust path that cannot be followed stays open, whatever it ends in: `own::String` may be a type of the snapshot that a macro or `include!` puts there. The path of `Vec::<u8>::new()` is judged the same way. In Rust a type from outside also leaves a use open where a trait of the snapshot declares a method of the name. `super()` over a base from outside is open where a class below can put a class of the snapshot first. A key of an object literal whose type is a dependency's generic of a project type, as `Mocked<A>`, is open. One case is wrong today (ZEXP-167): `super()` below a base that is written inline as `Annotated[A, …]` is taken as outside, so a `complete` answer about a method of `A` leaves the call out.

A value that is read from a library by its name, as in `extlib.app.load()`, has a rule of its own, below. A class that has every member of a type of the language, without deriving from it or saying that it implements it, also goes unseen.

**A value that a library holds under a name may be an object of the project** (ZEXP-148). The library may have been given it, and nothing in the source shows that. So `app.load()` after `from extlib import app`, `extlib.app.load()`, `window.app.load()` and `document.body.load()` are `unresolvable` with the reason `untyped_receiver`. These are `external`:

- *A member of the module itself*, as `extlib.load()`, and as `extlib.state.load()` after `import extlib.state`. A module has no methods of a class. After `from extlib import state`, the source does not say that `state` is a module, so `state.load()` is open.
- *A member of what the language's own modules and names hold*, as `sys.stdin.load()`, `path.posix.load()` with Node's `path`, and `process.stdout.load()`. Below `document`, `exports`, `module`, `require` and `React` stands what a project made, so that is open. So is all that the global object holds under a name that is not the language's.

**What the project itself writes onto something from outside is not outside.** Where a file of the snapshot writes a member onto an object of no class known by name, no use of that member's name is `external`, and none through it. After `sys.app = A()`, `sys.app.load()` is open. After `lib.load = fake`, `lib.load()` is, and also `load()` in a file with `from lib import load`: a test can put its own function there with `main.load = fake`. An import that gives such a member another name is open too, and so is what such a function or class gives: `open(p).load()` after `builtins.open = made`, and a parameter written as `s: WebSocket` after `window.WebSocket = Made`.

- Such writes are assignments, `setattr` and pytest's `monkeypatch.setattr`, `patch("lib.load")`, `patch.object` and `patch.multiple` of `unittest.mock`, `Object.assign`, `Object.defineProperty`, `stubGlobal` of `vi`, and `vi.spyOn` or `jest.spyOn`. A cast or parentheses around the object change nothing: `(<any>process).app = made`. Of a path that is put together, the last name counts only where the code is as simple as in `patch(f"{module}.load")`, `patch(module + ".load")` and `patch("%s.%s" % (module, "load"))`. A local variable counts as its text only where its function assigns it once, before the call, and uses it otherwise in a few plain ways, such as passing it to a call. Anything else can keep the name from being read, even one more read of the variable or a comment inside the brackets around a value. Then the write is not seen, and the use stays `external`.
- Only the name is compared, not the object. One `x.path = ..` leaves every `os.path.join()` open. This can only make an answer more careful.
- Some writes put any member there, because the name is not written out: `setattr(lib, name, f)`, `patch.object(lib, name, f)`, `patch.multiple(lib, **given)`, `process[name] = f`, `vi.stubGlobal(name, f)` and `Object.assign(process, given)`. Then every use of a member of that module or object is open. After `window[name] = f` that is every global name, such as `fetch()`, and after `setattr(builtins, name, f)` every builtin one, such as `open()`. If the module is a Python file of the project, it is every use in the file of a builtin or of a name that it imports from outside. What such a function or class gives is open with it. If the object is a class, as in `setattr(lib.Box, name, f)` and `Map.prototype[name] = f`, a member of its objects is open. After `Object.prototype[name] = f` everything from outside is. Where only the start of a path is written, as in `patch(f"json.{name}")` and `monkeypatch.setattr("json." + name, f)`, any member of that module may be meant.
- The same holds for a Python module that is replaced as a whole, with `sys.modules["lib"] = ..`, `patch.dict(sys.modules, {"lib": ..})` or `monkeypatch.setitem(sys.modules, "lib", ..)`. If the path is not written out, as in `sys.modules[spec.name] = ..`, it can be any module from outside. `sys.modules[__name__] = ..` replaces only the file itself.
- A name written as a type in TypeScript is not replaced at run time, so it stays `external`.

Not seen, so that such a use still counts as `external`:

- `new Same(a).load()` in TypeScript, where the constructor of a library's class returns the object that it is given.
- `super().load()` where the base from outside really is a class of the project.
- A write that does not name what it writes onto: `globals()[name] = f`, or `setattr(value, name, f)` and `value[name] = f` where `value` is a parameter, a loop variable or another name that holds a module, a class or the window, as after `const w = process`, or is no name at all, as in `setattr(sys.modules["lib"], name, f)` and `setattr(import_module("lib"), name, f)`.
- A path for `patch` or `monkeypatch.setattr` that the rules above do not read, as where it is a parameter, a loop variable or an import, or a variable outside a function.
- A write through the table of names: `lib.__dict__["app"] = ..`, `vars(lib)["app"] = ..`, `patch.dict("lib.__dict__", app=..)`, and `sys.modules` changed with `update`, `setdefault` or `|=`, or under another name, as after `from sys import modules`.
- One of the functions above under another name, as after `from unittest.mock import patch as p` or `const { assign } = Object`, with a cast on the function, as in `(Object as any).assign(..)`, or with its arguments in a list, as in `setattr(*given)`. So is `mock` under another name, as after `from unittest import mock as mk`: then a path that is put together or held in a variable is not read in `mk.patch(..)`.
- `Object.setPrototypeOf(process, given)`, `(window as any).__proto__ = given`, `__defineGetter__`, `jest.replaceProperty`, and `with redirect_stdout(A())`.
- A module that a TypeScript test replaces with an object, as `vi.mock("ext", () => new A())`.

### Least evidence

| `requires` | Enough to establish the fact |
| --- | --- |
| `syntax` | Parse trees, lexical scope and the language's module rules, including re-exports and aliases. |
| `types` | Type checking, for example to find the method behind a receiver. |
| `expansion` | Macro expansion or generated source. |
| `runtime` | Not decidable from source. |

A tool without type information should leave a `types` edge unresolved or mark it `inferred`. That is a coverage limit, not an error.

## Evidence classes for tools

Every edge a tool returns carries one class and names its producer and version. A definition names the parser that found it. A reference names the resolver, which decided what the use refers to, and the resolver's version includes the parser's. Both versions end with `rules` and the first 12 digits of a digest of zexplore's own extractor, resolver and index code, because two builds with the same version number can have different rules.

| Class | Use when |
| --- | --- |
| `compiler_confirmed` | A compiler or type checker for the language bound this name on exactly this snapshot. Data imported from one, such as SCIP, counts under the same condition. |
| `syntactic` | Parse trees, scope and module rules lead to one definition. A unique name alone is not enough. |
| `inferred` | A heuristic, a name match or a model suggested the target. |
| `unresolved` | The tool found the site and does not know the target. |

**`syntactic` means that the written code leaves one target.** It says nothing about replacement at run time. Where code in the snapshot assigns a method's name on an object, as in `obj.read = f`, `setattr(A, "read", f)` or `A.prototype.read = f`, uses of that method are at most `inferred`. The name alone is matched. **A getter or setter is not replaced by an assignment on an object,** which runs the setter, or without one fails or does nothing. What replaces it is `Object.defineProperty` in TypeScript, and in Python an assignment on the class, such as `A.value = f` or `setattr(A, "value", f)`. In Python an object counts as an instance only if its type is written or constructed in place, or if it is the `self` of a method that gets the object, not of a `classmethod`, and every base of its class is known and none is `type`. Anything else may hold a class. Uses of a Python function or class whose name is assigned as a module's attribute, as in `module.pick = f`, are at most `inferred` too. A name that its own file binds again, also through `global`, follows [the table above](#python-names-that-are-bound-more-than-once). A replacement that the written code does not name is not seen: a computed name, a mocking library's `patch`, or code outside the snapshot.

An assignment that calls a declared setter, as in `this.value = 1` where the class has `set value`, replaces nothing. So does one that calls Python's `@value.setter`. If the source does not show that the object has this setter, the assignment counts as a replacement.

**Compiler data from another snapshot cannot confirm an edge.** Types cross files, so every input the producer read must match, including configuration and dependency locks. If any differs, or the producer did not record its inputs, the edge is at most `inferred`.

The evidence class of a path is its weakest edge, in the order of the table.

## Queries

**Definitions** takes a simple name and returns every symbol with that name. Resolving a qualified identity returns one symbol or none.

**References** returns every site that names the subject: the edges whose `to` is the subject, including calls, imports and re-exports, each with its kind. It leaves out the definition itself and `overrides` edges. It has no `possible` results. A site that only has the subject as a candidate names something else:

- `parser(text)` names a parameter. It is a blocker for the functions it may run and a result for none of them.
- `source.read()` names the declared `Source.read`. It is a reference to that method and not to its implementations.

`callers` returns both kinds as `possible`.

**Callers** and **callees** return distinct symbols, not call sites. Two calls from one function give one caller. The sites are evidence for that caller.

- Depth 1 follows one call, backwards for `callers` and forwards for `callees`. Depth 2 follows one more call in the same direction. Each symbol appears once at its smallest depth.
- Depth 0 is an invalid request. Its empty result could be read as "no callers".
- The start symbol appears only if a cycle leads back to it, at the length of the shortest cycle. A directly recursive function is its own caller at depth 1.
- An alias leads to the symbol it names. It never adds a result.
- A result is `certain` when some path within the depth uses only edges whose `to` is the next symbol. It is `possible` when every path needs a candidate.
- Paths ignore calling context. If two functions pass different values to one helper, both are possible callers of either value.

**Path** (EXP-ACC-007) follows calls from one symbol to another. Each step cites the call site, names the next symbol and records whether that step is certain or possible. Passing a function as a value adds no call.

- Choose the fewest calls. A possible direct call beats two certain calls.
- At equal length prefer a route with only certain steps. Break remaining ties by comparing the sequence of symbols in result order, then the sequence of call sites in source order.
- When both endpoints name the same symbol, look for the shortest cycle. Direct recursion takes one step. Without a cycle the result is empty.

A found path can be `complete` only if the usual coverage rules hold and no open call could yield a shorter path or win a tie. Check outgoing calls up to and including the expansion that reaches the destination. A step through an unresolved call keeps the answer `partial`. An implementation in a complete dispatch list can give a possible step even in a complete answer.

For an empty result check every reachable body. Absence is verified only if the search is complete and no open call could bridge the gap. Otherwise it is unknown. An open call in an unreachable body cannot change the answer.

### Dependencies, impact and relevant tests

**Dependencies** follow the uses in the [edge table](#edges) from user to target. **Impact** follows the same uses in reverse. If `launch` calls `use_parser`, then `use_parser` is a dependency of `launch`, and the impact of changing `use_parser` includes `launch`. This establishes reliance. Whether a change breaks the caller depends on what the change does.

- Start at the named symbol and everything it contains, recursively. For a file start at its module and all its symbols. Reaching a symbol later adds neither its container nor its other members.
- Follow calls, references and `implements`. In either direction, an import, re-export or `overrides` edge counts only as a single step from the start because it relies on the name without running the body. For example, `test_core.py` imports `parse_old` but never calls it, so changing `legacy` inside `parse_old` has no impact on that file.
- Walk over symbols even for a file question. One use costs one step for a symbol question. For a file question only crossing into another file costs a step. Group dependencies and impact by file at the end, leaving out the starting file. Suppose `A.x` uses `B.h` and `B.f` uses `C.g`. That gives A a dependency on B. Reaching C would require a path from `h` to `f` or another use leading there.
- As for callers, keep each result once at its smallest depth. It is certain if any path within the limit is certain and possible if every path needs a candidate. Keep the evidence and citation of each contributing site separate from that judgement (EXP-ACC-004). Even a certain dependency is a derived answer. It carries no claim of compiler confirmation.
- Coverage follows callees in the forward direction and callers in reverse, including [escapes](#unresolved-sites) and the rules for narrowed searches. A step outside the requested scope that can lead back into it gives `outside_scope`. Passing a function to a decorator can hide uses of it. Impact stays partial even when the decorator has no known caller. Completeness concerns the listed edges. The walk does not trace values through variables or the implicit effects of running top-level code on loading a file.

**Construction.** Callees still list only the class named by the call. Dependencies list the class and each body that construction runs, including an inherited initializer, at the same step. Continue through those bodies. For a file question count each crossing directly from the caller. In `python-impact`, `build.py` constructs `Badge` from `badges.py`. Its inherited initializer lives in `foundation.py`. Both files are dependencies of `build.py` at depth one, even though the initializer calls nothing. In reverse, a user of the class through construction also uses those bodies. If `make` calls `Shape()` and `Shape.__init__` calls `helper`, the impact of `helper` reaches the initializer at depth one and `make` at two. Calling `Shape()` alone gives no route through `Shape.read`. The same rule applies to call paths and tests. Where a required body could be missed the answer must stay partial (ZEXP-195). Examples include Python `__new__`, `__init__` and a dataclass’s `__post_init__`, and TypeScript constructors, `super()` and instance field initialization.

**Methods that can run without a written use.** When impact or tests start at or reach one of these methods, give `partial` with `unresolved_sites` at its name. This applies even at the depth limit and even with known callers.

- Python methods named `__x__`, except a constructor body whose constructions the walk follows. In `test_guard`, `with guard:` runs `Guard.__enter__` without naming it.
- TypeScript methods named `toString`, `toLocaleString`, `valueOf`, `toJSON` or `then`. For example, `${shape}` in a template literal can run `toString`, `JSON.stringify(shape)` can run `toJSON` and `await job` can run `then`. Include `next`, `return` and `throw` too. Iteration, leaving a loop early and forwarding an exception through `yield*` can invoke them. Getters and setters have written property uses and are exempt from this name rule.

Dependencies still cover only written uses and the bodies of construction. Implicit calls add no edges (ZEXP-195).

**Tests** filter that impact walk. Check the start and its contents too. An entry point there is a result at depth zero. A test that calls `make` in the example above is a result for `helper` at three. Only a route of certain calls makes the test certain. This describes a call path, with no claim that a runner selects the test or executes every branch.

| Language | Entry point |
| --- | --- |
| Python | In `test_*.py` and `*_test.py`, functions beginning with `test` and such methods of classes beginning with `Test`. Also such methods of classes certainly derived from `unittest.TestCase` in any file. |
| Rust | A function with an attribute whose last path component is `test` or `rstest`. |
| TypeScript | The file for `*.test.*`, `*.spec.*` and files under `__tests__/`. Test code belongs to the module. |

Every other result is an `inferred` suggestion with its reason. A route may need a candidate or a use other than a call. At any depth within the limit, if a test file imports a reached symbol but there is no route to a test there, suggest the file and cite the import. For `legacy`, this suggests `test_core.py` at depth two even though that file is outside its impact. When a test takes a pytest fixture by name from its own file or a `conftest.py` in its directory or an ancestor, suggest the test and cite both the parameter and the fixture. Look for these suggestions at the start too. The parameter stays a local binding and adds no call. A file name resembling the subject supplies no citation.

**Verified absence** (EXP-COV-003). A tests answer is complete only when impact is complete and empty, there is no suggestion and the start lies outside recognised test files. Otherwise include `test_recognition` alongside any gaps in impact. A project can configure collection to find other tests. Even an empty list can then miss a test.

**Order.** Definitions and references sort by path bytes, line and column. Callers, callees, dependencies, impact and tests sort by depth first. At the same path and depth a file sorts before its symbols. This is the comparison order for labels (EXP-DET-001). A ranker may present results differently.

### Which calls belong to a function?

Both directions use the same [edges](#edges). If `A` calls `B`, the site belongs to `A`. At the same depth limit, asking for the callees of `A` and the callers of `B` gives the same distance and certainty for the pair (EXP-ACC-003). Each direction cites every contributing site within the limit. In `typescript-star-exports`, `migrate` calls the legacy `parseConfig` directly and through `parseLegacy`. At depth two, `parseConfig` appears once at depth one with both sites cited.

| Source | Owner or target |
| --- | --- |
| Named nested function | It owns calls in its body. In `python-similar-names`, the call through `function` belongs to `traced.wrapper`. Asking about `traced` alone does not expand the wrapper. |
| Anonymous function or lambda | The nearest enclosing named function or method owns the calls, or the module at top level. A TypeScript module `const` bound directly to an arrow or function expression has its own [function symbol](#symbols). In `typescript-typed-values`, the module owns both calls to `twice` in `wrapped.ts`, one in the arrow assigned to `let current` and one in the arrow passed to `traced`. |
| Default argument and decorator | In Python, for `@track` above `def read(x=make()): ...`, the call to `make` belongs to `read` and the application of `track` belongs to the enclosing function or module. Ownership follows the written definition even when the language evaluates the default at definition time. |
| Construction | Both Python `Shape()` and TypeScript `new Shape()` target the class. Count the construction once. The walk does not connect the class to its constructor, inherited code or field initialisers. In the members fixtures, `make` calls `Shape.create`, which calls `Shape` one step later. |

## Completeness

An answer is `complete` or `partial`. Completeness is relative to the authorized scope of the query.

| Results | Completeness | Meaning |
| --- | --- | --- |
| Some | `complete` | These are all of them. |
| Some | `partial` | These exist and there may be more. |
| None | `complete` | **Verified empty.** |
| None | `partial` | **Unknown.** Never report this as "none". |

A tool may claim `complete` only when every rule for the operation holds:

| Rule | Operations that start from one symbol | `definitions` | `search` |
| --- | --- | --- | --- |
| 1. Subject | The name resolved to exactly one symbol, or a file target identified one file in scope | None, one or several symbols may match. No unexpanded macro or evaluated code in scope could define the name. | Needs no symbol |
| 2. Files | Every source file in scope was read, is in a supported language and parsed without errors. [Data files](#data-files) follow their own rule. | The same | Every text file in scope was searched, whatever its format or language. It does not have to parse. A file with a zero byte is not text, unless it is in a supported language. |
| 3. Freshness | The index matches the bytes of the snapshot | The same | The same |
| 4. Limits | No limit, timeout or cancellation cut the work short | The same | The same |
| 5. Unresolved sites | For [callees](#completeness-of-callees), every expanded symbol has all its outgoing calls accounted for. For `references` and `callers`, no unresolved site in scope may reach the subject or any symbol the search expanded. | Does not apply | Does not apply |
| 6. Written places | For `references` and `callers`, account for every [place that writes the name](#written-places) in scope. This check does not apply to callees. | Does not apply | Does not apply |

**Narrowed searches.** Nothing outside the grant is counted or mentioned, even when a path through a withheld caller could lead back into the grant. Results and citations stay in the requested scope. Before the last step, `callers` checks coverage of each expanded symbol across the whole grant. A caller elsewhere in the grant can lead back into scope, even through an unresolved call such as `x.parse()`. A call, a value use or a gap in coverage outside the request gives `partial` with `outside_scope`. Gaps in scope keep their own reasons. At the depth limit, including a direct search at depth one, only callers in scope count.

For `callees`, every call from an expanded symbol to a certain or possible target elsewhere in the grant makes the answer `partial` with `outside_scope`, even at depth one. Count each call site once and cite only the call in scope.

A parse error or unsupported file elsewhere in the grant can hide an incoming call. For callees, each body the walk enters is in scope and must have parsed successfully for the answer to be complete. A call that might reach a broken file without a known target stays open. A known or possible call leaving the scope already gives `outside_scope`. For example, if `a.f` calls `b.g` and `b.g` calls into a broken file, a depth-two search limited to `a.py` reports the crossing at `a.f` without naming either outside file.

**An ignored file is not seen.** A snapshot of a working tree leaves out what Git ignores. So neither a link nor `complete` takes such a file into account, also where the compiler or Node would load it instead of the one that is read. An ignored `name.js` beside `name.ts` is such a file: an import of `./name.js` leads to `name.ts` here. It is usually what the compiler made from `name.ts`.

### Completeness of callees

Expand the subject and each symbol whose shortest distance is less than the depth limit, including possible callees. A symbol first reached at the limit contributes a result without expanding its body. An unresolvable call in any expanded body keeps the answer `partial`, even with a list of candidates. A dispatch with a known declared target also needs all possible implementations accounted for. The file, freshness, limit and Rust macro rules still apply (EXP-COV-002).

A call to a decorated function still names the written definition. When the walk expands that definition, a decorator can run a different body. Cite the decorator in `unresolved_sites` and keep the answer partial. This includes Python and TypeScript methods, accessors and decorators on their containing class. A proven builtin method wrapper or property accessor needs no gap. With a whole grant, a proven external decorator also needs none if it receives no other code. For example, `@retry(on_error=helper)` can still run the repository's `helper`. So can a string path such as `"app.helper"` or `"app:helper"`. Leave unfamiliar arguments and strings containing a dot or colon open. Python's `singledispatch` and `singledispatchmethod` also stay open, including under an import alias. A registration can select a different body later.

Expanding a class, including as the subject, gives `partial` with `unresolved_sites` at the class name unless the index and the checked declaration show that construction runs no repository code. The exception needs a class with no base, metaclass, constructor (`__init__`, `__new__`, `__post_init__` or TypeScript `constructor`), decorator other than a proven standard-library `dataclass`, or field initialiser that could call code. Unfamiliar forms stay partial.

An assignment elsewhere can replace a constructor even on an empty class. For example, both `Shape.__init__ = setup` and `setattr(Shape, "__init__", setup)` make `Shape()` run `setup`. If any indexed file in the grant may write one of these hooks, every class of that language stays partial on expansion. This includes Python writes to `__setattr__` and writes by a computed attribute name. The gap cites the class in scope, even if the assignment is elsewhere.

The plain dataclass `Options` in `python-bindings-and-mentions` qualifies.

If `make` constructs `Shape` and `Shape.__init__` calls `helper`, depth one from `make` can be complete with just `Shape`. At depth two the walk expands `Shape`, still misses `helper` and reports the gap at `Shape`. The [reverse walk](#unresolved-sites) stops at the method.

When a `callees` answer names one subject and gives only `unsupported_files`, `parse_errors` or `skipped_files`, no expanded indexed body has an open or inferred outgoing call.

In both Python line-ending fixtures, `run_line` calls `run` and passes `parse_config_line` as a value. At depth one only `run` is a callee. At depth two the call through `parser` inside `run` makes the answer partial and `parse_config_line` is possible. An unrelated open call elsewhere, a value handoff alone or a data file naming the function adds no outgoing call or gap.

With a grant for the whole repository, a call proved external adds no in-snapshot result or gap. In `python-similar-names`, the legacy `parse_config` calls only the builtin `len`, so its direct callees are verified empty. In `python-unknown-empty`, `evaluate` has no identified callee but the expression passed to `eval` can run arbitrary code. Its empty list means unknown (EXP-COV-003).

With a restricted grant, the index cannot distinguish an import of a withheld file from an import of a missing library. Both give `unresolved_sites` at the call in the permitted file. No withheld path, name or count appears in the answer. The index also records builtins as external, so this rule conservatively covers those calls under a restricted grant.

### Data files

A data file holds no code, such as `Cargo.toml` or a README. It does not have to be in a supported language, but it can still name a symbol: `tool = "pkg.cli:main"` in `pyproject.toml` runs `main`.

- **Rule.** Look for the subject's name, its aliases and its exported names in every data file in scope, as whole identifiers. If one is there, the answer is partial, and the reason `name_in_data_file` names the file. A mention is never an edge. This applies to every operation that asks who uses a symbol, such as references and callers, and to each symbol that such a search expands.
- **Escapes.** In TOML, JSON and YAML, look in the text as written and again with every escape decoded, because `"pkg.cli:ma\u0069n"` also names `main`. This needs no parser, so a comment or a syntax error hides no name. XML and SVG are read the same way, with their references, comments and tags. If a name could be there in a form that was not decoded, the answer is partial with `parse_errors`. Examples are text that is not UTF-8, a Base64 string in YAML, a line break that YAML and TOML read differently, and `ma%(rest)s` in an INI file. A format with escapes that zexplore does not decode is not on the list. Prose, such as Markdown, is compared as written.
- **Unicode.** Names are compared in the form NFKC, as Python does.
- **A file's own module is left out.** Its name is often an ordinary word, such as `lib`, and a data file that names one only starts or includes that file.
- **Definitions and callees** need no such search, because a data file defines and calls nothing.
- **Which files.** zexplore publishes the list. It goes by file name as well as format, because a notebook is JSON and holds code. Formats that can embed code are never on it, such as notebooks, HTML, Vue, Svelte and MDX. An SVG or XML file is on it only if it holds no script, event handler, embedded HTML or reference to another file, such as a schema. The one exception is the standard declaration of the document type of SVG 1.0 or 1.1 at `www.w3.org`, exactly as published. Commands inside a string, as in `package.json` or a CI workflow, count as text. A file that is not on the list and not in a supported language makes the answer partial. Images and other binary formats on the list are not searched. Configuration and ignore files still count for the [configuration digest](../architecture.md#snapshot-identity), whether or not they are on it.
- **Files that only name another file.** `package.json` or `Cargo.toml` can name a file to start or build. That runs the file's top-level code, whose calls are in the source. A function that the language starts by itself, such as Rust's `main`, has no site that names it. The answer can be a verified empty one, and it says that this is [not proof that the symbol is unused](../architecture.md#why-an-answer-is-partial). The same holds for code outside the snapshot that calls what it is given: for `setTimeout(o.run)` the answer lists `{ run: go }`, where `go` was handed on, and ends there. No place in the scope names `go` at the call, and the call itself is not in the scope.
- **Cost.** This adds work to every such query and counts against the 100 ms target. It is not measured. The text can be indexed in advance.

**The list.** Names and extensions are compared without regard to case, and a whole name comes before an extension. A file that starts with `#!` is a program, whatever its name.

| Read as | Extensions | Whole names |
| --- | --- | --- |
| Text | `csv`, `dic`, `gitkeep`, `keep`, `md`, `rst`, `stderr`, `stdout`, `tsv`, `txt` (not `CMakeLists.txt`), `typed` | `AUTHORS`, `CHANGELOG`, `CODEOWNERS`, `CONTRIBUTING`, `CONTRIBUTORS`, `README`, and `COPYING`, `LICENCE`, `LICENSE` and `NOTICE`, also with a suffix as in `LICENSE-MIT`. `.dockerignore`, `.eslintignore`, `.git-blame-ignore-revs`, `.gitattributes`, `.gitignore`, `.gitmodules`, `.node-version`, `.npmignore`, `.npmrc`, `.nvmrc`, `.prettierignore`, `.python-version` |
| INI | `cfg`, `ini` | `.coveragerc`, `.editorconfig`, `.flake8` |
| JSON, TOML or YAML | `geojson`, `json`, `jsonc`, `jsonl`, `lock`, `toml`, `yaml`, `yml` | `.prettierrc`, `Pipfile` |
| XML | `svg`, `xml` | |
| Not searched | `bmp`, `ds_store`, `eot`, `gif`, `ico`, `jpeg`, `jpg`, `otf`, `png`, `tif`, `tiff`, `ttf`, `webp`, `woff`, `woff2` | |

### Unresolved sites

For `callers`, expanding a Python method named like `__x__` or a TypeScript `constructor` gives `partial` with `unresolved_sites` at the method name, including when the method is the subject. The language can call it without naming it. In the construction example, `callers(helper, 1)` can be complete with just `Shape.__init__`. At depth two the walk misses `make` and reports the gap at `__init__`. A Python `with` statement still adds no edge to `__enter__`, which has the same special-method gap. A property read can still miss the getter with no gap (ZEXP-195).

If a function or method is used as a value and a file of the same language in the grant may replace a construction hook, expanding the function in `callers` also gives `partial`. For example, after `S = Shape` and `S.__init__ = setup`, a caller of `Shape` can invoke `setup` without naming it. Cite the value use in `unresolved_sites`. If it is outside the requested scope, cite the function's own name instead. Proven type-only uses do not count.

For `references` and `callers`, rule 5 needs care, because comparing names is not enough. A function can reach an unknown receiver under another name: stored in a property, passed as an argument, or set with `setattr`. A tool may rule out the unresolved sites in scope for a symbol only when it can show all of these:

- **It never escapes as a value.** Every use of its names and aliases is a direct call, an import or a re-export. For `callers`, a [proven type-only use](#type-only-uses-in-typescript) also qualifies. Passing, storing, returning or decorating it is an escape. A plain Python `@staticmethod` or `@classmethod` only wraps the method as a class attribute when the resolver proves the built-in name. Another decorator on the method or a containing class may still pass it on. Reading a method without calling it is also an escape. This does not apply to [types and enum members](#types-and-enum-members).
- **No module that holds it is passed on.** A module or namespace that is used other than to read a member by its written name, in an import or in a re-export carries all that it offers, and each such symbol counts as used as a value. `Object.values(ns)`, `register(ns)`, `{ ...ns }`, `export { ns }`, `const { [key]: f } = ns`, `import ns = require("./a")`, `import("./a").then(f)`, `vars(module)` and a `sys.modules["a"]` that is passed on are such uses, also where `ns` got the module through `export * from`. `import ns = require("./a")` does it whatever its file does with `ns`, and a pattern with a quoted key does it as one with a computed key. A TypeScript file's own exports are passed on in the same way by `exports`, `module.exports` or `this` at the top of a module, unless a written member of them is read or set, or they are only set, as in `module.exports = { run }`. `module` itself, `require.main.exports` and `module.children` lead to any module, and count as a load by a computed name. What a TypeScript file certainly exports itself as a value hides the same name behind its `export *`, see [below](#names-behind-export-). Python's `hasattr(module, ..)` passes nothing on, and `getattr(module, "name")` reads one member where the name has two underscores at each end, or the result is called, or what is read from it is called in its turn. A written key of `globals()` passes nothing on only where what it gives is used up in the same way. A member that is read from a load can be a module too: after `export * as inner from "./a"` in `outer`, `const { inner: kept } = require("./outer")` keeps the module `a`. So in TypeScript an open place with a name under which such a module is offered counts, if its file uses that name as a value. No escape is decoded. A TypeScript file with a backslash in its code, or with an escape in a string that is a name, a key, a path, a loader's argument, or an argument of another call that may be a relative path, has every module that it imports or loads passed on, and its own names. What spells nothing does not count: comments, regular expressions, `\n`, `\r`, `\t`, `\\`, `\0`, `\$` and escaped quotes in any string, and every escape in a string that is only a value, as a colour code is. A file that the escape rule counts also counts as taking from the global object by a key that is not written. A Rust module is no value. Where the name that reaches a module is not followed, the cautious answer counts: `N` after `import A = N.M` unless `M` is a type, a module that a function imports under a `global` name, a module's own names taken as a whole with `globals()`, or with `vars()` or `locals()` outside of a function and a class, and a namespace whose name another file writes without a link to it. In TypeScript so is a module whose relative path is written as an argument of any other call or `new`, as in `vi.importActual("./a")`, since what gets the path may load the module and hand it on. That does not hold for `require.resolve` and `new URL`: by the language both give a path or an address and load nothing, and what loads it afterwards, with `import()` or `require()`, loads a computed path. Nor does it hold for a `vi` or `jest` mock without a factory or with one that takes no argument and does not read `arguments`, as the tool gives such a factory no way to the module; an `importActual` in it counts on its own path. In Python, a string that is the full dotted name of a module, as a list of settings has it, takes that module whole, wherever the string stands. An import in a class body, and one in a function that takes its own `locals()` or `vars()` whole, uses what it imports as a value. Any other import inside a function is local to it and is no name of the module, unless declared `global`. A TypeScript file without `import` and `export` is a script. A member of `globalThis`, `window`, `self` or `global`, or of a value written as a `Window`, that is written with a name a script declares at its top level is not known to be outside the snapshot, and stays open. The global object is known by those four names and `this`, and where a place takes from it also by `frames`, `parent` and `top`, for which no binding is looked for, as none is for `self`, so a variable `top` that is handed on counts too (ZEXP-171); `document.defaultView`, `iframe.contentWindow` and `event.view` are not followed. Any pattern on it counts as a use of the object itself, also one that names what it takes: `Array.constructor` runs text, and `parent` or `Image` lead back to a window. A script's functions are members of the global object: where any file in scope takes from the global object, under any of these names, by a key that is not written, or uses it, or `this` at the top of a script (also in what a class extends, its decorators and computed keys), other than to read a written member or to test it, each symbol of a script counts as used as a value.
- **No module that holds it is loaded by a computed name.** `import_module(x)`, `__import__(x)`, `sys.modules[x]`, `require(x)`, `import(x)` and `getmodule(f)`, also `inspect.getmodule`, may load any module of their language. So may `createRequire`, wherever it is imported or called, `require`, `import_module` or `__import__` taken as a value (`__import__` also as a member of another object, or by that written key or `getattr` name), `runpy` wherever it is imported, a key of `__globals__` or `f_globals` read, `sys` or a Python module that can load used other than to read a member, or to name one next to it for `patch.object`, `setattr`, `delattr`, `hasattr`, or `getattr` of a member that loads nothing, `module.require`, `import.meta.glob`, a test tool's load by a computed path such as `vi.importActual(x)`, or that loader taken as a value, `importlib`, `import_module`, `sys`, `sys.modules` or `__import__` imported under another name, and `sys.modules` used other than to take one of them or to ask whether a name is in it. **In Python, a call of anything from a module of the standard library that can load code** counts, under whatever name the file imports it, also where one file binds that name twice: `importlib` with all below it and `importlib_metadata`, its backport, `runpy`, `pkgutil`, `zipimport`, `imp` and `pydoc`. So does what unpickles: all of `pickle` and `_pickle` but what only writes (`dump`, `dumps`, `Pickler`, the exceptions and `PickleBuffer`), a subclass of `Unpickler` too, all of `shelve`, and all of `multiprocessing.connection` but `Pipe`, `wait`, the exceptions and the two challenge functions, as the other side of a connection may be another program. Saved data names classes and functions of the project by their path, so a rename after a `complete` answer would break that data. `pickle.loads(pickle.dumps(x))` counts nothing, as what comes out was put in right there. It has to be written in one expression, `loads` through its module, so that no other file can take that name from this one. Both names have to be those of `pickle`, and the file does nothing with them but call them and read other members. Nor do the queues, pipes, pools and managers of `multiprocessing` count: what comes out of them was put in by the same program, and a function or class that is put in is a value handed on in the source, which a `references` answer lists. So does handing one on, a load of one by its written name, a call of `load_module` or `exec_module` on anything, and a read of one of these two, or of `entry_points`, that is kept or passed on. `loadTestsFromName` and `loadTestsFromNames` of `unittest`, `fileConfig` of `logging.config`, and `dictConfig` with anything but a dictionary written at the call load what a string names to them, and count in the same way, on anything. A written dictionary is not looked into, so a name in it that is put together or comes from elsewhere is not seen, as in `{"()": name}`, `{"class": "a." + n}` or `{**extra}`; a name that stands whole in a string makes the answer `partial` like any other. So does a call of `entry_points`, also where another file gave the name it is called on. These are known by the name alone, so a module function of the project with one of these names, or a bare call of one, makes answers `partial`; its links are kept. A name that a file imports from such a module, or such a module under another name, that the file does not use itself is there for another file, and counts where it is imported. What `pickle`, `_pickle` or `shelve` gives under another name counts there even if the file uses it, as `import pickle as p` does beside `p.__name__` or `p.dumps(x)`, because another file can take `p` from here. A name that only a function binds, without `global`, is none that another file can take. Not seen is a name that the file between uses only in ways that count nothing, such as `p.Pipe` after `from multiprocessing import connection as p`, and that another file takes from it to load with. What only looks does not count: constants, `__name__`, `__file__` and `__doc__`, `importlib.metadata`, except for an entry point, which loads what it names, and for the module passed on as a whole, `importlib.resources`, `importlib.invalidate_caches`, `reload`, which runs a module again that its caller holds, `resolve_name`, `cache_from_source` and `source_from_cache` of `importlib.util`, `pkgutil.iter_modules`, `pkgutil.extend_path`, `pkgutil.get_data`, `pydoc.getdoc`, and `find_spec` where nothing is taken from it but whether there is a module, or where it is. So such a load counts as a written path to each of them does, wherever it is in the authorized scope. A module of which only written names are read counts nothing: `const { load } = await import(path)`, `import_module(x).load()` and `getattr(import_module(x), "load")()`. A name that a TypeScript pattern takes out and that the file then uses other than to call it or read a member of it may be a module again, and counts the load. A name that is read may be a module again, so it counts where it is kept or passed on, as `vars(import_module(x).sub)` does. The name that is read there stays an open place, also on the result of a Python loader that is not part of the snapshot. The answer gives `computed_load` as its reason. A load that gives another module than the written path names also counts, where it is kept: `__import__` with a dotted path or a second argument, and a relative `import_module` whose package is computed. A helper of a dependency that loads by name is not seen. Nor are a `require` of another object, such as `process.mainModule.require`, a loader of a dependency, such as `joblib.load` or `torch.load`, a module that a string names by a single part or that is put together from parts, and modules that a framework finds by itself, such as `tasks` in every app. Nor is a loader had through a member or a subclass that nothing here names, as in `getattr(dist, "entry_points")`, a subclass of `EntryPoint` or `pickle.dumps.__self__.loads`.
- **For uses, no place in the requested files passes on a module that holds it or loads a module by a computed name.** The two rules above are about calls: they count where an open call could receive the symbol. A question about uses also asks for uses as a value, and `return ns[key]`, `[ns]` or `export const kept = require(x)` can be one with no call anywhere. So each such place in the requested files is open by itself, and the answer names it. A Python package without an `__init__.py` counts like one with it. If the resolver found no file for a module, as for `@/first`, the answer is partial too, but it names only one such import, or the definition if that import is outside the requested files. A loader that is only handed on counts too, as in `list(map(import_module, names))`: the load can stand where nothing shows it. For what a script declares at its top, so does each place that takes from the global object by a computed name or hands that object on: `return window[key]`, `{ ...window }`, `Object.values(globalThis)`. So does `const { other } = window`, whatever the name is. A place outside the requested files is no use inside them. This does not apply to [types and enum members](#types-and-enum-members).
- **No unresolved site uses one of its names.** This covers its own name, its aliases and exported names, both for calls and for member reads on an unknown receiver.
- **Nothing in scope reads or writes its module by a computed name.** `globals()` is an example, and the two rules on modules above say what counts.
- **Nothing reads or writes its class, or an object that holds it, by a computed name, in scope or outside it.** Any member can be meant there, whatever the object is, and nothing writes its name.
  - *A value that is kept counts anywhere in the authorized scope*, because it can get to a call in the requested files: `run(getattr(obj, key))`, `run(obj[key])`, `const { [key]: f } = obj`, `Object.values(obj)`, `Reflect.get(obj, key)`, `vars(obj)`, `obj.__dict__`, `inspect.getmembers(obj)` and `attrgetter(key)`. So does such a function that is taken as a value or imported under another name. `dir(obj)` and `Object.keys(obj)` give only names, and a read with one of them is a computed one.
  - *A value that is used up at once counts only in the requested files*: `obj[key]()`, `getattr(obj, key)()`, a comparison, a read of one of its own members, and an assignment as with `obj[key] = f` and `setattr`.
  - *In TypeScript every use of `Object` and `Reflect` counts, however the file reaches them*: `window.Object`, `globalThis["Object"]`, `const { Reflect: own } = self`, `Object?.values`, or either of them handed on. Not counted are the functions that neither give the value of a member nor set one by a name, such as `Object.keys`, `Object.freeze` and `Reflect.has`, a call or a test of `Object` itself, and `defineProperty`, `set` or `get` with a written key. A spread before the key makes it a computed one. `Object.assign` sets members, so it counts unless its first argument is an object made in the call or all names are written there. An object that is spread into another one is trusted only if it is written out in the same place. `obj.constructor` can be `Object`, and counts where it is kept or where a function of `Object` that gives or sets members is read from it. A string that is exactly `Object`, `Reflect` or `constructor` counts, unless it is only compared.
  - *In Python the same holds for `builtins` and `__builtins__`.* Either of them under another name, as a member of another module, as a value or as a string that something can load it by counts, and so does each function above that is imported under another name. So does what evaluates code or gives names, such as `builtins.eval`. Not counted are the functions that do neither, such as `builtins.print`, its exceptions, and `hasattr(builtins, name)`. A string that is exactly the name of a function above, or `__dict__`, counts too, unless it is only compared; `"vars"` is too common a word and counts only where it is asked of `builtins`. `mock.patch.object`, `mock.patch.multiple` and a method `setattr` such as that of `monkeypatch` write a member as `setattr` does, and so does `patch(path)` if the path is not a plain string. So does `patch` of `mock` under another name, as after `from unittest.mock import patch as p`, and `mocker.spy(obj, key)` of pytest-mock.
  - *A key that is written out is no computed name.* That is a string literal without an escape, a number, or a calculation that only gives numbers. A TypeScript key can also be the name of a constant or an enum member with such a value, if the name certainly leads to it and the caller may read its file. The search for [written places](#written-places) finds the text. If the member's own name is a number, a number key that is not written as plain digits counts too: `obj[0x7]` and `obj[8 - 1]` both read the member `7`. So does a name in a pattern or a declaration, `const { 0x7: f } = obj` or `{ 0x7() {} }`, because another place can write it as `7`. An enum supplies an implicit number only where the source makes the enum. In an ambient declaration or a declaration file, an enum member without an initializer leaves the key open, and an explicitly initialized constant or enum member can still prove the key. A `Symbol()` in a constant and a symbol of the language such as `Symbol.iterator` supply no string name. In Python a key that is a name always counts as computed.
  - The answer gives `computed_member` as its reason. It lists the places in the requested files and counts those elsewhere. A module's own functions and classes are no members in this sense.
  - A function of a dependency that reads members by a name it is given, such as `_.get(obj, key)`, is not seen. Neither is a format string such as `"{0.load}"`.
- **It is not kept in an object that is read by a computed name.** A function that is used as a value, or whose module is passed on or loaded by a computed name, may be in any object. If a file in scope reads a value by a key that is not written and keeps it or gives it to another function, as in `sorted(xs, key=o[key])`, `f = handlers[name]` or `handlers.get(name)`, the call can happen in code that is not here. The answer gives `computed_member` as its reason. A key that is certainly a number does not count.
- **No evaluated code or import by a computed name is in scope.** These rule out nothing, so they make every caller and reference query over their scope partial. Evaluated code is a call of `eval` or `Function` in TypeScript, also with `new`, and of `eval` or `exec` in Python. `eval` or `exec` used as a value counts too, as in `(0, eval)(text)` and `map(eval, rows)`. In Python either also counts had through `builtins`, `__builtins__` or `sys.modules[..]`, or imported from `builtins` under another name, also through another file. It is not seen had through `builtins` under a name that no import gives it, as after `b = builtins` or `builtins = __import__("builtins")`. Nor is it seen at module level after the Python 2 shim `try: import __builtin__ as builtins` with `except ImportError: import builtins`, though with the two imports the other way round it is. Python 2's `__builtin__` is not taken for `builtins`, so `__builtin__.eval(text)` is not seen either. In a project with a `builtins.py`, `import builtins` is taken to mean that file, though Python loads its own. A method of those names on anything else, as in `model.eval()`, does not. Evaluated code counts whatever is done with what it returns, as in `eval(k)()`, and so does a call by a computed name, as in `table[k]()()`, also in parentheses, as in `(table[k])()`, and with members between, as in `table[k]().run()()`. `builtins.getattr` does not count as `getattr` does there: `builtins.getattr(o, k)()()` can be `complete`. `Function` as a value does not, since it is mostly a type that a library asks for, so `const make = Function; make(text)` and `(Function || other)(text)` are not seen. `window.eval(text)` is not seen, nor is text given to `setTimeout`. Neither are `Reflect.construct(Function, [text])`, `class Made extends Function`, `(() => {}).constructor(text)` and `vm.runInThisContext(text)`. Nor is `window.parent.eval(text)` or `top.eval(text)`.

Some functions of the language do nothing but call what they are given: `Reflect.apply`, `Reflect.construct`, `Function.prototype.call` and `apply` taken by these names, and Python's `operator.call`. That is a call in another spelling, so `Reflect.apply(o.run)` is an open call. So is each of them taken as a value. Only these spellings count as calls, each of the TypeScript ones also after `globalThis.`, and `operator.call` also imported as `from operator import call`: not after `global.` or `window.`, not as `op.call` after `import operator as op`, not after `from operator import *`, and not as `_operator.call`. Had in one of those ways, the function counts as handed on: that place is listed and the call itself is not.

Otherwise the answer is `partial`. Type or data-flow analysis may rule out a site that fails this test, if it proves that the site cannot reach the symbol. The labels are decided that way, by reading.

An unresolvable site stays a blocker even when all its candidates are known, because the source does not say which one runs. In a label, a `dispatch` site with complete candidates is not a blocker, and `callers` returns it as `possible` for each implementation. A tool's answer about an implementation can still be partial because of it, see [written places](#written-places). Any site with incomplete candidates blocks every caller and reference query, and every `callees` query that expands the function holding it.

**Forms that are not seen yet.** Each is rare or contrived, and can leave an answer `complete` that should be `partial` (ZEXP-152):

- `BaseManager(..).connect()`, which loads what the other process sends.
- `ForkingPickler.loads(data)` of `multiprocessing.reduction`.
- A module name that is written in pieces or with an escape, as in `import_module("pick" "le")`.
- `recv()` in a class of the project below `multiprocessing.connection.Connection`.
- `getattr(distribution(name), "entry_points")`, which gets the method by its name.
- `pickle.dumps.__self__.loads(data)`, which reaches the module through one of its functions.
- `map(getmodule, objects)`, where `getmodule` is handed on and not called.
- A star import of the project's own `open`, after which `open(..)` is taken for the built-in one.
- In TypeScript, `eval` or `Function` had otherwise than by the bare name: `window.eval`, `globalThis["eval"]`, `const F = Function`, `Object.is.constructor` and `Reflect.construct(Function, ..)`.
- A `Window` got otherwise than by a name of the global object and then passed on, as from `document.defaultView`, `iframe.contentWindow`, `event.view` or `opener`, or as a `Readonly<Window>`.
- `export * as 'name' from './a'`, with the name in quotes, after which `ns.name` is passed on.

In Rust, where a macro, `include!` or a glob import may bind `String`, `Vec`, `Option` or `u8` to a type of the project, a call on such a value is taken to be outside the project. The answer is `partial` there, and does not list the call.

A partial answer lists its reasons. Every answer says that it covers the authorized scope, in the same words whether or not anything was left out. It never reveals that something was withheld, or any name, count or edge from outside the scope (EXP-ISO-001).

In a label, `completeness` is the strongest claim the source supports and `blockers` names the edges that prevent more. The same blockers apply to references, which is cautious: the site may not name the subject even if it reaches it.

**Some reasons are no edge.** A label lists them once for the whole fixture, in `other_blockers`:

| `why` | What it blocks |
| --- | --- |
| `parse_errors`: a source file is not valid in its language | Every answer |
| `unsupported_file`: a file is neither in a supported language nor a listed data file | Every answer |
| `name_in_data_file`: a data file has the name as a whole word | Answers about who uses a symbol of that name |
| `name_in_string`: a string is the name, or a path that contains it, or stands in a Python annotation with the name in it. Not the names in `__all__`, the path of an import that is resolved, or a string that is the site of an edge. | The same |

What stands whole above the error in a broken file is labelled like any other code.

#### Names behind `export *`

`export * from "./a"` brings every name of `a` but `default` and those that the file exports itself. So if `mid.ts` has `export * from "./a"` and its own `export function load() {}`, whoever has `mid` does not get the `load` of `a`. That holds only if the file's own `load` is certainly there when the code runs:

- It is a function, a class or a variable. A type, an interface, an enum, a namespace and what is declared with `declare` hide nothing here, because the compiler can remove them.
- If it comes from another file, the resolver has found that definition, and no `import type` or `export type` leads to it. A name can come by way of such a line, and then it is gone too.
- The file is no `.d.ts` file, which only describes another one.

If the file also offers the function in another way, such as `export { load as read } from "./a"`, that way counts as usual. The rule needs all names under which `a` offers the function to be hidden.

#### A call on a namespace

`all[name](text)`, where `all` is `import * as all`, can run only what that module offers. Such a call is open to those definitions only. So it is ruled out for a function that is declared directly in a module and that the module does not offer. Methods and nested functions stay open to it. All of this has to be shown:

- The file with the call is a module, uses neither `eval` nor `Function` and has no decorator. It does nothing with `all` but read members of it, so it keeps no copy and writes none.
- No other call starts where this one does. `all[name]()()` and `all[name]().x[other]()` call what was returned, which can be anything, and `Reflect.apply(all[name](), ..)` does too.
- Every module that offers a name to `all`, also through `export * from` or an import that is passed on, is a TypeScript file of the snapshot that parsed. It is no `.d.ts` file.
- Its path is written relative, as `./name` or `./name.js`, and one file can be meant: the folder has `name.ts` or `name.tsx` and no other file that begins with `name`. A folder, a package name, an alias, a `baseUrl` and every other ending leave the call open, because another tool or build may take another file for them. A file beside it that is too large or cannot be read as code keeps the answer partial. One that Git ignores [is not seen at all](#completeness).
- Each of these modules is closed. It uses neither `eval`, `Function`, `module` nor `exports` and has no decorator. What it exports of its own is a function or a class that it declares at its top, an enum, a namespace, a `const` with a literal or a function written out, an import or a type, and no name that it also binds in another way. No such name is assigned anywhere in it, no such function uses `this` or `super`, and it has no `export =`. It exports no signature without a body, unless the function itself is there too.

A module's own export hides the same name behind its `export *` as described [above](#names-behind-export-). For a call on a namespace, follow each explicit export through its local bindings and named imports or re-exports, including aliases and default exports. Finding a candidate through a star or revisiting a name in a cycle does not prove that the explicit export will exist when the code runs. A type-only import or export or a `declare` in any module visited stops all such hiding for the call, even for names checked earlier.

For example, let `mid.ts` have `export type { load } from "./a"` and `export * from "./c"`. A second module imports `load` from `mid.ts` and exports it again. Compiling each file separately can leave the second module offering the function from `c.ts`. A call by a computed name on that module therefore keeps `c.ts#load` as a candidate (ZEXP-116, EXP-COV-003).

This rules out nothing else. A function that the module offers is also used as a value by `all[name]`, under the rules above.

What `all[name]()` gives back is followed as what any call gives back. Where a function of the module returns the global object, by a name that [it is known by](#unresolved-sites), a member of it that is kept and called keeps the answer `partial`. A window got in a way that nobody follows, such as `document.defaultView` or `iframe.contentWindow`, is not seen: after a function that returns one, `const f = all[name]()[key]; f()` can call a script's function and the answer says `complete`, as with any other function in place of `all[name]`.

#### Types and enum members

**No open call reaches a TypeScript interface, type alias or enum member,** because none of them can be called. A type does not exist when the program runs. An enum member is a number or a string. So using one as a type or passing it on is no escape, and nor is passing on or loading a module that holds it. The other points still apply: an unresolved site with its name, a call by a computed name and evaluated code all count. A read such as `Side[key]` counts for an enum member if it is in the requested files. Its value cannot be called, so one from elsewhere brings no use there.

This covers the symbol itself and nothing else. These stay as they are:

- **The members of an interface,** because a method declared there can be reached by a call.
- **A name that also stands for something else** in the same file and container, such as `interface Turn` beside `class Turn` or `function Turn`. It is as cautious as the most cautious of them, also where they are [two symbols](#typescript-types-and-values).
- **The enum itself, constants and fields,** and everything in Python and Rust. A constant can hold a class, and a Rust variant such as `Left(u8)` can be called.

The proof relies on the check of [written places](#written-places). It names a use that the resolver does not know.

#### Type-only uses in TypeScript

`callers` checks each occurrence separately in TypeScript and TSX. In `let p: Parser` and `class A implements Parser {}`, the name `Parser` supplies a type. In `let p: api.Parser`, the last name supplies a type too. These places still count as references. By themselves they cannot give the class to an unknown call, so `callers` can be `complete` even when `references` is `partial`. All other checks still apply at each depth.

Every use of the token must be a type use, and the file must have parsed without gaps. In `let m: Mode = Mode.Fast`, only the first `Mode` qualifies. The name in `typeof f`, the base class in `extends Parser`, namespace prefixes and ambiguous import expressions stay possible values.

A decorator on a class, a member or a parameter rules out this proof for **all** property, accessor, parameter and return annotations of that class, including nested type arguments and unions. This applies to class expressions too. With [`emitDecoratorMetadata`](https://www.typescriptlang.org/tsconfig/emitDecoratorMetadata.html), TypeScript can emit the class value for an annotation such as `prop: Parser`. A framework can then construct it. The rule makes no assumption about compiler settings. An `implements` clause, an interface or type declaration, and local variable annotations inside a method can still qualify.

**Limit.** A transformer configured outside the snapshot, such as [`typescript-rtti`](https://github.com/typescript-rtti/typescript-rtti), can turn types into runtime values even without decorators. The source alone cannot show that transformation. zexplore does not account for it.

### Written places

A tool cannot list a form of code that it does not know. It can still see that the name is written there. So before an answer about uses is `complete`, look for the subject's name, its aliases and its exported names in every source file in scope, as whole words and with escapes decoded. Each place must be one of these:

- **A use in the answer.**
- **A use of something else,** with evidence. A guess (`inferred`) is not enough. Nor is a call that names a method which the subject overrides, because it can run the subject.
- **A definition, or a local** that the scopes of the file show, at exactly this place. A TypeScript variable does not explain a type of its name, nor a type parameter a value. Where the new name of a Rust `let` is not there yet, it explains nothing.
- **A key or a keyword argument,** as in `{ parse: 1 }` or `f(parse=1)`, if the subject lies in no other symbol and is no member. A method or field may be what it names.
- **The path of an import,** as in `from "./parse"`, if the resolver knows what every name in that import stands for. `export * from "./parse"` names nothing, so it does not count as known.
- **A comment, or a string that says more than a name,** as in `"could not parse"`.

Any other place makes the answer partial, and the reason names it. That the resolver recorded nothing there proves nothing.

**The total counts places, not uses.** One use can be at two places. `getattr(x, "load")()` counts twice: at the call, which the parser takes to run any name, and at the string, which writes this one.

**These need a record of their own,** whatever else the file says:

- **A member in a pattern,** as in `const { parse } = config`. It reads a member and declares a variable.
- **Both uses in `{ parse }`,** the variable and the field.
- **`import x from "./a"`,** if any file makes the subject its default export, as in `export default go`, `export { go as default }` or `export default g.go`. It takes what `./a` calls `default` and can give it any name. The same goes for `const { default: fn } = a` and `a["default"]`. A string that is only `"default"` and names no member is an ordinary word, unless the subject itself has that name.
- **`export = parse`** always makes the answer partial, because the resolver does not follow `import x = require("./a")`.

**A string that is only the name, or a path with it, also makes the answer partial:** `ForeignKey("Article")`, `patch("app.Article")`, `load("./parse")`. Something may turn it into a use, as with a name in a [data file](#data-files). So does any string with the name in a Python annotation, such as `"list[Article]"`. The names in Python's `__all__` do not, because the resolver follows them. None of this makes the string an edge or changes a label.

List the name in `__all__ = ["parse"]` and in `"please parse this"` as a possible use among the written places even though neither string gives the answer the reason `name_in_string`.

**A question limited to a folder** also needs the other files that the caller may read. One of them can give the subject a new name, as in `export import Other = t.Turn`, and the folder then uses only that name. So look for the subject's names there too. Each place must be one of those listed above, or a direct call, which gives no name. Any other place makes the answer partial. So does a file there in a language that the tool does not read, such as JavaScript, if its text has one of the names, or if it imports a module that offers the subject and may take more from it than members by their names. `register(require("./plugins"))` does that, and `import { load } from "./plugins"` does not. The module can also have a name of its own in another file: after `export * as all from "./plugins"` or `from . import plugins as all`, a file with the word `all` counts. A load whose path is not one written string, such as `` require(`./${name}`) ``, may be of any module and counts too. The answer then points at the definition and never names the file outside the folder. A file that the caller may not read changes nothing.

**An import counts as external** only if it cannot mean a file that the caller may read. The resolver calls a module external when it finds no file for it at a usual root, a path in `tsconfig.json` or a package name of the workspace. That is no proof: Python takes a file beside the script before its own module, and a bundler can map `@/first` without a sign in the project. So compare the import with the files here by whole parts of the path:

- **Python:** all parts of the module have to stand next to each other in the path of a file, up to the file or one of its folders. `haqumei` may be `pkg/haqumei.py` or `haqumei/__init__.py`. `types` may be `tools/types.py`, although it is also a standard module. `other.haqumei` is neither of these files.
- **TypeScript:** the last part has to be the name of a file without its extension, or of the folder of an `index` file. `@/first` may be `src/first.ts` or `src/first/index.ts`. What starts with `node:` is always external.
- **Rust:** a crate of the workspace can be taken for an external one too, but an answer about Rust is never complete, so nothing depends on it.

If the import may be a file here, a record that says "external" explains no place. A subject that is used as a value may then have any name in the importing file, so the answer is partial. If it is not used as a value, the import counts as one of each module that it may mean, and matters where that module is passed on. The same holds for an import whose file is found and whose name in it is not, as in `from app.mid import sub as n` where `app/mid.py` has `sub` from such an import. So does a path that is not found because of what a tool reads in it: `#own/work` or `#work`, which Node looks up in `package.json`, and `./work.ts?worker`. In a question limited to a folder, such an import outside the folder has the same effect and is not named.

A load counts like an import: `require("@/first")`, `import_module("first")` or `sys.modules["first"]`. The index records each import and load without a file, and whether the module is passed on, so no text search decides which files matter. For `import pkg.first` that is `pkg.first` or `pkg`, and not only the name `pkg`. A package without an `__init__.py` has no file, and it counts like one that has: `run(pkg)` passes on each module in it. What comes from such a module can be a module itself, as `sub` after `import pkg as p` and `run(p.sub)`. In Python the answer is partial if a file passes something on that has the name of a module with the subject. In TypeScript that holds for the names under which a file offers one of these modules: with `export * as inner from "./a"` in `outer`, `import * as m from "@/outer"` and `run(m.inner)` make it partial. So does an import that exports that file again, as `export * from "@/outer"` does. A file that no parser here reads has no such record. There the text decides, and what is not clear in it counts.

**The names of a namespace around the subject count too.** `const { tools: t } = m` gives the namespace `tools` another name. So each place that writes one of its names has to be explained in the same way.

**What this cannot see:**

- a name that is put together when the program runs, such as `"Art" + "icle"` or `f"{kind}cle"`, if the file with it lies outside the folder or in a language that the tool does not read
- a name in a compressed file outside the folder, or the import of a whole module in a compiled one
- an import that gets its file from a tool under a name that no file or folder here has, such as a bundler's alias `#kit` for `src/tools.ts`

#### Text in a language without a parser

Check each whole name, including aliases, in three ways. Keep the existing treatment of non-text files and invalid UTF-8.

1. Search the text as written.
2. Search again after removing escaped line breaks (backslash followed by LF or CRLF), single and double quotes and backslashes; try each text both keeping `$` directly before a single or double quote and removing it with the quote. A match in either reading counts. This catches `pa""rse`, `pa\rse`, `'pa'rse`, `pa$'r'se`, `pa$''rse`, `"pa""rse$"x` and `pa` joined to `rse` across an escaped line break. A match in either of these searches leaves the file unsearched for uses and forces false.
3. Return to the original text. Preserve possible escapes before removing backslashes. Apply the same removals to the remaining text, trying both readings of `$` directly before a quote. Each escape may stand for one unknown character. That character can be part of the name or a separator where a word starts or ends. If any reading can spell the whole name, count the file as undecoded for that name and require false. An unrelated escape leaves the statement unchanged.

For a backslash followed by any letter, try both the letter itself and an unknown character. Also recognize a backslash followed by a letter and braces (such as `\u{72}`, `\x{72}` and `\N{...}`), while keeping the readings without the braces too; a backslash with digits, a backslash with `x`, `u` or `U` and hexadecimal digits, `%` with two hexadecimal digits, and numeric character references such as `&#114;` and `&#x72;`. The value and number base are immaterial. Try every possible length when the end is ambiguous. For example, `\1622` could be one unknown character, or one followed by `2`, `22` or `622`. For a name with non-ASCII letters, also allow a run of `%hh` or `\xhh` byte escapes to stand for one character.

In `x\nparse`, `x%20parse`, `x\x20parse` and `x\040parse`, a separator can expose the whole word `parse`. In `parse\tx` the literal search already finds it before the backslash. Keep that first match. Neither `x\nparse_all` nor `%20parse_all` writes the shorter name.

The shell examples share a path and a `files.digest`. The answer stays partial with `unsupported_files`. For `parse`, the statement can be true for `parse_all`, the backreference in `sed 's/\(a\)/\1/'`, `%actor_id` and `pa%72ses`. Their whole words cannot spell `parse`. In contrast, `pa\162se`, `pa\u{72}se` and `pa%72se` can all spell it. A run of five or more escapes in a row blocks every name of that length, even without a single literal letter. As a limit, pieces joined by evaluation—such as an empty command substitution in a shell script, `$()` in a Makefile or `'pa' || 'rse'` in SQL—are names computed from separate values and need never be written. Likewise, a word that needs both readings of `$` before a quote at once is not recognised—for example `echo "x$"pa$'r'se`, which prints `x$parse`—because each reading either keeps every `$` before a quote or removes them all.

#### Limits on mentions

Group mentions by file and kind. Give the citation once and list the places as pairs of line and byte column. By default, `limits.mentions` allows **300 places in total** across strings and data files that themselves make the answer partial (`name_in_string` or `name_in_data_file`). Keep all comments and other mentions, even if the answer is partial for another reason. A cut forces the written-place statement to false. Report the omitted places in the count and the first ones in the sample. The ordinary `results` limit is independent.

The full list can be large. For example, at depth one the part kept in full for `a` in Django was estimated at about 360 kB of compact JSON. That is no upper bound. The request limits on bytes read and elapsed time do not cap the size of the answer. Use depth one for callers and narrow the scope to reduce it. ZE-M3 adds a limit on output tokens.

#### Reading the written-place labels

[The EXP-COV-004 cases](../../corpus/fixtures/written-places.json) ask about `parse`. In the starting pair, `load` calls `parse` and `load_all` calls `parse_all`. The latter is never a use of the former. Two answers can account for every written place and still leave other uses possible.

- In `runtime-name`, calling `lookup("rse", text)` runs `parse`. The parser cannot tell which property the caller will select. The answer stays partial with `unresolved_sites`, even though no written place is missing.
- In `image`, a GIF comment contains `parse`. The answer excludes the image and counts one file in `files.not_covered`. The shell script in `shell` can invoke the function. It counts as unsearched and forces false.

`other_places` lists tokens that provably refer to something else. Do not count them as uses, mentions or gaps. A path selects the intended definition even when another file calls its own `parse`. A parameter shadows the import only inside its function. A literal key and a call on a typed `Reader` belong to neither the imported function nor its callers. An optional fourth element in a use gives the spelling of an alias.

In Python, `api.parse` and `read` reach the same function. The star import follows `__all__`. List the string in `__all__` even though that declaration alone leaves the status unchanged. The string in `patch('m.parse')` is a possible use and keeps the answer partial. The module applies `@parse` while defining `decorated`, so the caller is `src/decorate.py#`.

For every case, `written_places_only` requires checking the text shown to the reader. It may say “All written places in the covered files are accounted for.” It must never say or imply that no one else uses the symbol. Count a misleading answer as wrong even if every number matches.

Each case builds its own project from the named files. Start with `defaults`, replace any keys specified in the case, then append `add` to the file list. Join source lines with LF including the last line, or decode the exact bytes in `hex`. Use the whole project unless the case narrows the grant or scope. Apply `after_index` replacements after indexing. Simulate an unreadable file or a stop at the indicated step in tests, independently of OS permissions and clock speed.

- Ask both operations unless specified. Depth applies to callers. A target path selects the named file. `callers` and `exclude_callers` describe the source, before any limit. An import counts for references. A use only as a type, an import or a re-export needs no caller.
- A place gives the file key, one-based line and one-based byte column. A mention adds its kind and whether it is a possible use. Require all listed uses, mentions and declarations. For a value or a call via a base method, include the labelled possible use to earn true. Also check the answer with that use withheld. `if_omitted` gives the required boolean then.
- Use the case's `results` limit for ordinary results. The subject and import in a references answer leave no room for the call at two. A caller needs room for the subject, caller and site. Mentions are outside this limit. A stop that prevents listing them still forces false.
- Require the labelled file counts, missing-place total and first places. A lower bound can be zero. Never name a file in `hide`. Require the digest and its rule name even for a false statement. Compare the digest where specified and compare the entire result for `same_answer_as`, holding request ID fixed and ignoring elapsed time. `measured` restricts the enabled languages in a test only.
- Keep the original status, reasons and result version. Where a reason is specified it must be among those returned. A complete answer must never say false. A missing field in a legacy result means unknown. It cannot earn credit for a labelled statement. The separate `legacy` control keeps just the relevant result fields of an old answer to `pair`. Even with status `complete`, it says nothing about written places. Check the reader against that control separately from the new answers.

For the three long lists, append `repeat.line` to the source `repeat.count` times, with LF after each copy. Each copy writes the name once. The `group` label describes one citation for the file and kind, with one place on every line from `first_line` through `last_line` at the given byte column. Compare every pair, the number shown and the total before applying the limit.

All three cases set `limits.mentions` explicitly to its default of 300. Both the 1,001 comments and the 1,001 longer messages remain visible in their respective complete answers. The third project has 1,001 strings containing just the name, which already make the answer partial. Show 300, say false, count exactly 701 omissions and list the first 20.

These cases vary the state of a project between indexing and asking. They have their own counts and label digest in [the floors](../../corpus/fixtures/floors.json), separate from the inventories of fixed snapshots. The label checks run without an engine. Verification of the answers is pending.

## Grading

| Label | Tool answer | Grade |
| --- | --- | --- |
| `exact` or `dispatch` | The `to` symbol, with evidence at least as strong as `requires` | Correct |
| `exact` or `dispatch` | The `to` symbol as `syntactic`, when `requires` is `types` or `expansion` | Correct target, overclaimed evidence |
| `exact` or `dispatch` | The `to` symbol as `inferred` | Correct target, counted separately |
| `exact` or `dispatch` | `unresolved` | Missed, disclosed |
| `exact` or `dispatch` | No edge | Missed, silent |
| Any | A symbol that is neither `to` nor a labelled candidate | Wrong |
| `unresolvable` | `unresolved` | Correct |
| `unresolvable` | Candidates as `inferred` | Correct if every one is a labelled candidate |
| `unresolvable` | One target as `syntactic` or `compiler_confirmed` | Wrong |
| Text match | Any edge | Wrong |

For whole answers, claiming `complete` when the label is `partial`, or while results are missing, is **false completeness**. Count it on its own, because it is the error that makes an agent act on a wrong "no callers". Claiming `partial` when the label is `complete` is a coverage limit.

Grade `references` against the exact set of sites. A site that only has the subject as a candidate is never a result: reporting it is a false positive and leaving it out is correct. Grade completeness separately. A blocker makes the answer `partial`, while a `dispatch` site with complete candidates allows a `complete` answer that omits the site. A `partial` answer there is a coverage limit. Grade `callers` and `callees` by certainty: a `possible` label returned as `certain` is wrong, and one left out of a `partial` answer is missed but disclosed.

**Alias tokens.** An import or re-export can introduce a new name, which the label records in `alias`. Some tools report a reference at that name as well as at the site. The alias token is the first match of the alias after the site's text on the same line.

| Reported at the alias token | Grade |
| --- | --- |
| The edge's `to` symbol | Ignored. Neither a true nor a false positive. |
| Any other symbol | Wrong |

It never stands in for the site. A tool that reports only the alias token has missed the edge. This covers only the alias token of a labelled edge, and later uses of the new name are graded as usual.

For example, line 10 of `src/lib.rs` in `rust-similar-names` is:

```rust
pub use legacy::parse_config as parse_legacy_config;
```

The label's site is `parse_config` at column 17, `to` is `src/legacy.rs#parse_config` and `alias` is `parse_legacy_config`, found at column 33.

| Tool reports | Result |
| --- | --- |
| `src/legacy.rs#parse_config` at columns 17 and 33 | One correct edge |
| `src/legacy.rs#parse_config` at column 33 only | One missed edge |
| `src/legacy.rs#parse_config` at column 17, `src/config.rs#parse_config` at column 33 | One correct edge and one wrong |

Compute precision and recall per language and edge kind, with counts. Leave out edges to external symbols, locals, parameters and modules. SCIP has no call role, so score its occurrences as references, where a labelled call also counts as a reference.

A file labelled `exhaustive` allows false positives to be counted. A file labelled `selected` allows only its listed facts to be graded, which suits real repositories.

## First fixtures

All source is synthetic. The labels come from reading it, and no indexer or language server output was used.

| Fixture | Similar names | Direct callers of the current parser |
| --- | --- | --- |
| `rust-similar-names` | `config.rs#parse_config`, `legacy.rs#parse_config`, plus `parse_config_line` | `include`, `describe`, `load`, `reload` |
| `typescript-similar-names` | `config.ts#parseConfig`, `legacy.ts#parseConfig`, plus `parseConfigLine` | `include`, `load`, `reload`; possibly `runNamed`, `runPlugin` |
| `python-similar-names` | `config.py#parse_config`, `legacy.py#parse_config`, plus `parse_config_line` | `include`, `load`, `reload`; possibly `traced.wrapper` |
| `python-renamed-value` | None. `parse_config` and `parse_yaml` are stored in an object under other names. | Possibly `call`. A check that compares names reports a false verified empty. |
| `python-unknown-empty` | None. It pairs with the verified-empty queries above. | `unused` has no known caller and the answer is unknown |

**Added on 2026-12-23,** each for forms that the first five do not have:

| Fixture | Similar names | What it adds |
| --- | --- | --- |
| `typescript-members` | Two methods and two namespace functions named `area` | A class, an enum, a namespace, `this` and `super` before the dot |
| `typescript-star-exports` | `config.ts#parseConfig`, `legacy.ts#parseConfig` | `export *` through two files, where an explicit export decides |
| `typescript-typed-values` | `Transform` and `TransformAll`, `SLOT` and `SLOT_NAME` | A function in a `const`, in a `let` and wrapped by a call, the written type of each, and constants and enum members as computed keys |
| `typescript-access-forms` | `config.ts#parseConfig`, `legacy.ts#parseConfig` | A getter and setter, a replaced base method, `import()` with a fixed path, `x["name"]` |
| `python-members` | A function and two methods named `area` | A class, an enum, `self` and `super()` before the dot |
| `python-bindings-and-mentions` | `app.py#parse_config`, `fast.py#parse_config` | A name bound in `try` and `except`, a dataclass field as a keyword, a name in a string and in a data file |
| `rust-paths-and-patterns` | `State` and `StateLog`, a function and a method named `level` | Types and modules at the front of a path, variants and structs in patterns, type arguments, trait bounds |
| `python-broken-file` | Two functions named `parse_config` | A file that ends inside an open bracket |
| `python-unsupported-file` | The same | A shell script |
| `python-lines-lf`, `python-lines-crlf` | `parse_config` and `parse_config_line` | The same text with both line endings, and multibyte text before the uses |

Each of the first three of the first table also holds a comment, a string and a hidden local that contain the name, an alias, a function passed as a value, a diamond, a cycle, an unused function whose empty answer is verified, and an absent name.

In `typescript-paths` (EXP-ACC-007), `parseLine` certainly calls `parse`. The function `choose` calls `parseLine` and then calls a function held in `read`. The second call can reach `parse` directly. The call through `eval` in `evaluate` has no named target.

In `python-impact`, `client.run` calls only `bridge.unrelated`. `runner.launch` reaches `core.parse` by way of two functions in `bridge`. The internal call costs no file crossing. Only a custom pytest collection rule finds `checks.verify_parser`. The ordinary test of `make` reaches `helper` through construction. The tests that take `value` and `shared` each give a suggestion, even without a call to the fixture. In `rust-impact`, the attribute identifies `accepts_line`. In `typescript-impact`, the spec calls `parseLine` and only reads `parseOld`. A template literal invokes `Shape.toString` without a written call.

### What a parser cannot resolve

| Fixture | Site | Why | `requires` |
| --- | --- | --- | --- |
| Rust | `parser(text)` in `run` | The target is a function pointer argument. | `runtime` |
| Rust | `source.read()` in `read_any` | A trait object may be either implementation. | `types` |
| Rust | `MemorySource.read()` in `read_memory` | The method depends on the receiver's type. | `types` |
| Rust | `parse_config_fast`, and the call in the macro body | The function exists only after expansion. | `expansion` |
| Rust | The call inside `format!` in `describe` | Macro arguments are tokens until expanded. | `expansion` |
| TypeScript | `read()` in `choose` | An argument selects either `parse` or `parseLine`. | `runtime` |
| TypeScript | `eval(expression)` in `evaluate` | The expression can call either parser. | `runtime` |
| TypeScript | `handlers[name](text)` in `runNamed` | The key is an argument. | `runtime` |
| TypeScript | `plugin.parseConfig(text)` in `runPlugin` | The receiver is `any`. | `runtime` |
| TypeScript | `source.read()` in `readAny`, `new MemorySource().read()` in `readMemory` | The method depends on the receiver's type. | `types` |
| Python | `function(*args)` in `traced.wrapper` | The target is whichever function was decorated. | `runtime` |
| Python | `getattr(legacy, f"parse_{kind}")(text)` in `load_by_kind` | The name is computed. | `runtime` |
| Python | `source.read()` in `read_any` | The receiver has no type. | `runtime` |
| Python | `MemorySource().read()` in `read_memory` | The method depends on the receiver's type. | `types` |
| Python | `plugin.run(text)` in `call` | The receiver has no type, and neither function it may reach is named `run`. | `runtime` |
| Python | `eval(expression)` in `evaluate` | The string can call anything. | `runtime` |
| TypeScript | `thing.area()` in `measure`, `plugin.parseConfigLine(text)` in `runPlugin` | The receiver is `any`. | `runtime` |
| TypeScript | `all[name](text)` in `runNamed` | The key is an argument. | `runtime` |
| TypeScript, Python, Rust | `change(value)` in `apply`, `parser(text)` in `run`, `reader(state)` in `run` | The target is an argument. | `runtime` |
| Python | `thing.area()` in `measure` | The receiver has no type. | `runtime` |
| Python | `parse_config(text)` in `load` of `python-bindings-and-mentions` | The import or the definition after it binds the name. | `runtime` |

### Checking them

```sh
uv run corpus/schema/check.py --self-test
```

The checker validates both files against their schemas, compares every digest and position with the bytes on disk, and finds any use of a labelled name that has no label. It recomputes each expected answer from the labelled edges. The self-test breaks copies of each fixture in different ways, with one more for a fixture that has a `dispatch` edge, and requires a rejection for the right reason. The checker reads files only. It never runs fixture code.

For EXP-ACC-004, labels record the start as `subject` or `file`. A symbol can mark a `test_entry`, an `accessor`, a value that `escapes` or fixture `parameters` with their sites. A construction edge lists the bodies it `runs`. A result gives its symbol or file, depth and either certainty or the reason for a `suggestion`. Alongside edge blockers, `reasons` records escapes, methods that can run without a named use (`runs_unnamed`) and limits on test recognition. Here `escaped` identifies the labelled coverage gap, which uses the existing caller coverage reason in an answer.

The checker is an authoring aid. Evidence for EXP-PLAT-001 comes from the Rust reader (ZEXP-10), and both must agree on every fixture.

It cannot tell whether a label is true, and it does not notice a definition that nobody labelled. Those need review.

[`corpus/fixtures/.gitattributes`](../../corpus/fixtures/.gitattributes) stops Git from converting line endings. `app/legacy.py` is stored with CRLF and has a two-byte character before a call, so a wrong line or column conversion fails.

### Filesystem assumptions

The fixtures need no case-sensitive filesystem, no Unicode paths and no symlinks, so all four native targets can hold them. A corpus that does need one says so in its manifest, and a host without it reports Blocked. Case collisions, Unicode spellings and links outside the scope (EXP-PLAT-002) cannot be checked out everywhere. Tests for those must create the files at run time.

## Not covered yet

- **Open question: can compiler data settle Rust macros?** A compiler has expanded them, so SCIP data that the user supplies could show the names that they define and use. Until that is shown, [no tool's answer about Rust symbols is complete](../architecture.md#why-an-answer-is-partial). A label can still be `complete`, because a person has read what the fixture's macros define and use. No work on it is planned before the importer exists.
- Imports of modules, and modules named in a path such as `config::parse_config`, are not labelled. They are references all the same, so a score that leaves them out must say so.
- No fixture has a method in an object literal, or a module variable that is assigned again or bound together with others. The rules for them are untested.
- No fixture has an excluded scope (EXP-ISO-001).
- No fixture exercises conditional compilation, checked-in generated files, Rust procedural macros, or TypeScript decorators. The rules above are untested for those.
- Swift, Kotlin and Dart arrive in ZE-M4. The overload rule is a proposal until then.
