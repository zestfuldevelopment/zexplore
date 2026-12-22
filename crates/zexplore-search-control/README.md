# zexplore-search-control

The control arm (`CC-L`) of the [evaluation protocol](../../docs/evaluation/protocol.md): a stdio MCP server with one tool, `search_literal(text, path_prefix?)`. It shows how much an agent gains from any extra search tool, so that a graph can be compared with it. It is a test instrument, not the zexplore MCP server.

```sh
zexplore-search-control [<repository>]   # default: the current directory
```

- **Matching** is fixed-string and case-sensitive, using ripgrep's own libraries. A match is a matching line.
- **Results** are sorted by path bytes and then line, with 3 lines of context either side, printed as ripgrep prints them.
- **Limits** are 200 matches and 32,000 bytes, closing notice included. A cut result says so.
- **Files** are chosen as ripgrep does: hidden files, binary files and files in the repository's ignore files are left out. Ignore settings from outside the repository are not used.
- **`path_prefix`** is compared with paths from the repository root as text, so `src` also selects `src2/`. It is never opened, and links are not followed.
- **Guidance** sent to the agent is the sentence fixed in section 2 of the protocol.
