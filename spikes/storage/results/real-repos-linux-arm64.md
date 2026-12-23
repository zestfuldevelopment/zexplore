# The SQLite store on nine real repositories

Two runs on a shared Linux ARM64 host with 20 CPUs, 2026-12-23, from 00:31:40 to 00:32:39 UTC. The [README](../README.md#real-repositories) says what they show and what they do not.

The rename is a simulation that keeps the qualified name.

## Run 1

Size of each repository and its index.

| Repository | Tracked files | MiB | Indexed files | Definitions | References | Without target | Database MiB | Load before / after |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| cargo-codesign-rs | 84 | 0.9 | 34 | 668 | 6,717 | 5,673 | 0.5 | 3.90 / 3.90 |
| tellus | 319 | 4.4 | 162 | 10,585 | 92,026 | 64,894 | 7.3 | 3.90 / 3.91 |
| tokio | 900 | 6.4 | 824 | 12,530 | 112,443 | 99,048 | 8.2 | 3.91 / 3.91 |
| vercel-error | 96 | 0.4 | 42 | 240 | 4,669 | 3,645 | 0.3 | 3.91 / 3.91 |
| glm-acp-agent | 101 | 1.8 | 83 | 1,534 | 53,115 | 45,547 | 3.0 | 3.91 / 3.83 |
| vue-core | 705 | 6.6 | 493 | 6,361 | 169,170 | 142,200 | 10.0 | 3.83 / 3.85 |
| chibi-yomi | 46 | 1.2 | 27 | 294 | 5,793 | 5,088 | 0.4 | 3.85 / 3.85 |
| s7commplus | 257 | 3.4 | 174 | 5,152 | 88,226 | 67,915 | 6.2 | 3.85 / 3.85 |
| django | 7,109 | 44.4 | 2,942 | 47,347 | 627,959 | 486,582 | 47.2 | 4.10 / 4.65 |

Queries. Median / p95 in milliseconds.

| Repository | Definitions | References | References, most used name | Open, then references |
| --- | ---: | ---: | ---: | ---: |
| cargo-codesign-rs | 0.003 / 0.006 | 0.008 / 0.040 | 0.039 / 0.041 | 0.095 / 0.14 |
| tellus | 0.004 / 0.082 | 0.063 / 1.22 | 1.17 / 1.21 | 0.25 / 1.16 |
| tokio | 0.005 / 0.12 | 0.082 / 0.62 | 1.27 / 1.32 | 0.25 / 1.16 |
| vercel-error | 0.003 / 0.004 | 0.013 / 0.068 | 0.067 / 0.069 | 0.10 / 0.17 |
| glm-acp-agent | 0.003 / 0.005 | 0.047 / 0.26 | 0.25 / 0.26 | 0.17 / 0.41 |
| vue-core | 0.004 / 0.019 | 0.14 / 1.10 | 1.05 / 1.08 | 0.36 / 1.88 |
| chibi-yomi | 0.003 / 0.004 | 0.008 / 0.013 | 0.011 / 0.012 | 0.092 / 0.11 |
| s7commplus | 0.003 / 0.007 | 0.034 / 0.24 | 0.32 / 0.33 | 0.14 / 0.53 |
| django | 0.004 / 0.043 | 0.22 / 1.63 | 1.55 / 1.59 | 0.47 / 2.11 |

Checking the disk for changes. Median / p95 in milliseconds.

| Repository | Size and time of every file | `git status` | Hash every file |
| --- | ---: | ---: | ---: |
| cargo-codesign-rs | 0.047 / 0.048 | 3.64 / 6.23 | 0.96 / 1.15 |
| tellus | 0.35 / 0.38 | 15.6 / 16.2 | 3.25 / 3.69 |
| tokio | 0.53 / 0.59 | 16.5 / 29.3 | 6.31 / 9.21 |
| vercel-error | 0.053 / 0.058 | 2.24 / 4.41 | 0.40 / 0.43 |
| glm-acp-agent | 0.056 / 0.059 | 5.09 / 8.53 | 1.14 / 1.25 |
| vue-core | 0.42 / 0.43 | 27.7 / 28.7 | 5.22 / 5.74 |
| chibi-yomi | 0.025 / 0.026 | 3.62 / 6.30 | 0.70 / 0.75 |
| s7commplus | 0.14 / 0.15 | 22.1 / 35.0 | 2.37 / 2.65 |
| django | 8.59 / 11.7 | 63.1 / 81.4 | 50.0 / 51.7 |

Storing an edit. Median / p95 in milliseconds.

| Repository | One file | Largest file | Its rows | Simulated rename | Its uses | First load (median / slowest of 3) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| cargo-codesign-rs | 0.27 / 4.15 | 1.86 / 4.98 | 1,248 | 0.41 / 8.36 | 40 | 29.6 / 36.3 |
| tellus | 2.72 / 16.8 | 22.9 / 30.8 | 9,532 | 10.3 / 15.7 | 615 | 111 / 113 |
| tokio | 0.27 / 8.63 | 7.05 / 11.9 | 1,768 | 5.47 / 11.5 | 537 | 123 / 127 |
| vercel-error | 0.20 / 3.10 | 0.71 / 0.76 | 509 | 0.34 / 8.09 | 91 | 22.2 / 24.9 |
| glm-acp-agent | 0.94 / 12.1 | 13.8 / 19.2 | 6,470 | 11.7 / 16.9 | 306 | 60.9 / 70.7 |
| vue-core | 0.43 / 10.5 | 16.8 / 21.7 | 7,575 | 7.29 / 12.9 | 1,113 | 162 / 162 |
| chibi-yomi | 0.47 / 7.28 | 1.11 / 4.23 | 773 | 0.64 / 4.25 | 33 | 26.4 / 26.6 |
| s7commplus | 1.16 / 10.9 | 14.1 / 19.4 | 5,501 | 6.54 / 12.4 | 1,000 | 98.6 / 101 |
| django | 0.58 / 12.1 | 48.7 / 53.3 | 15,063 | 14.1 / 24.6 | 2,833 | 655 / 707 |

## Run 2

Size of each repository and its index.

| Repository | Tracked files | MiB | Indexed files | Definitions | References | Without target | Database MiB | Load before / after |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| cargo-codesign-rs | 84 | 0.9 | 34 | 668 | 6,717 | 5,673 | 0.5 | 4.65 / 4.65 |
| tellus | 319 | 4.4 | 162 | 10,585 | 92,026 | 64,894 | 7.3 | 4.65 / 5.64 |
| tokio | 900 | 6.4 | 824 | 12,530 | 112,443 | 99,048 | 8.2 | 5.64 / 5.64 |
| vercel-error | 96 | 0.4 | 42 | 240 | 4,669 | 3,645 | 0.3 | 5.64 / 5.64 |
| glm-acp-agent | 101 | 1.8 | 83 | 1,534 | 53,115 | 45,547 | 3.0 | 5.74 / 5.74 |
| vue-core | 705 | 6.6 | 493 | 6,361 | 169,170 | 142,200 | 10.0 | 5.74 / 5.44 |
| chibi-yomi | 46 | 1.2 | 27 | 294 | 5,793 | 5,088 | 0.4 | 5.44 / 5.44 |
| s7commplus | 257 | 3.4 | 174 | 5,152 | 88,226 | 67,915 | 6.2 | 5.44 / 5.44 |
| django | 7,109 | 44.4 | 2,942 | 47,347 | 627,959 | 486,582 | 47.2 | 5.25 / 4.91 |

Queries. Median / p95 in milliseconds.

| Repository | Definitions | References | References, most used name | Open, then references |
| --- | ---: | ---: | ---: | ---: |
| cargo-codesign-rs | 0.003 / 0.006 | 0.008 / 0.040 | 0.039 / 0.040 | 0.26 / 0.36 |
| tellus | 0.004 / 0.081 | 0.061 / 1.21 | 1.17 / 1.21 | 0.24 / 1.08 |
| tokio | 0.005 / 0.12 | 0.086 / 0.64 | 1.29 / 1.33 | 0.27 / 1.22 |
| vercel-error | 0.003 / 0.004 | 0.012 / 0.067 | 0.065 / 0.068 | 0.28 / 0.42 |
| glm-acp-agent | 0.003 / 0.005 | 0.046 / 0.26 | 0.25 / 0.26 | 0.17 / 0.42 |
| vue-core | 0.004 / 0.019 | 0.12 / 1.08 | 1.05 / 1.07 | 0.30 / 1.62 |
| chibi-yomi | 0.003 / 0.004 | 0.008 / 0.012 | 0.011 / 0.012 | 0.092 / 0.10 |
| s7commplus | 0.003 / 0.007 | 0.032 / 0.24 | 0.31 / 0.33 | 0.14 / 0.53 |
| django | 0.004 / 0.043 | 0.23 / 1.66 | 1.56 / 1.60 | 0.47 / 2.15 |

Checking the disk for changes. Median / p95 in milliseconds.

| Repository | Size and time of every file | `git status` | Hash every file |
| --- | ---: | ---: | ---: |
| cargo-codesign-rs | 0.084 / 0.088 | 5.47 / 5.85 | 0.89 / 1.06 |
| tellus | 0.35 / 0.37 | 15.2 / 15.6 | 4.48 / 4.79 |
| tokio | 0.53 / 0.56 | 16.5 / 29.1 | 5.81 / 6.21 |
| vercel-error | 0.053 / 0.056 | 3.59 / 4.33 | 0.40 / 0.45 |
| glm-acp-agent | 0.056 / 0.061 | 4.97 / 8.54 | 1.45 / 1.55 |
| vue-core | 0.82 / 0.93 | 16.1 / 28.4 | 5.64 / 5.97 |
| chibi-yomi | 0.025 / 0.026 | 5.51 / 6.10 | 0.70 / 0.77 |
| s7commplus | 0.14 / 0.14 | 22.1 / 34.5 | 3.33 / 3.52 |
| django | 7.96 / 8.83 | 62.5 / 76.3 | 51.2 / 51.5 |

Storing an edit. Median / p95 in milliseconds.

| Repository | One file | Largest file | Its rows | Simulated rename | Its uses | First load (median / slowest of 3) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| cargo-codesign-rs | 0.45 / 7.48 | 1.88 / 8.60 | 1,248 | 0.46 / 10.2 | 40 | 41.1 / 45.2 |
| tellus | 3.56 / 15.8 | 22.6 / 29.5 | 9,532 | 8.80 / 14.9 | 615 | 115 / 117 |
| tokio | 0.29 / 8.67 | 6.86 / 12.9 | 1,768 | 5.16 / 11.4 | 537 | 121 / 122 |
| vercel-error | 0.19 / 3.71 | 0.71 / 0.77 | 509 | 0.34 / 7.50 | 91 | 26.9 / 26.9 |
| glm-acp-agent | 0.88 / 10.5 | 13.8 / 19.2 | 6,470 | 11.6 / 17.7 | 306 | 59.7 / 76.2 |
| vue-core | 0.43 / 9.95 | 16.4 / 22.4 | 7,575 | 7.20 / 13.0 | 1,113 | 157 / 160 |
| chibi-yomi | 0.47 / 4.59 | 1.11 / 4.36 | 773 | 0.63 / 4.79 | 33 | 23.8 / 25.7 |
| s7commplus | 1.13 / 11.0 | 14.3 / 20.1 | 5,501 | 6.20 / 12.4 | 1,000 | 96.0 / 98.4 |
| django | 0.57 / 12.4 | 47.8 / 49.3 | 15,063 | 11.3 / 20.5 | 2,833 | 688 / 708 |
