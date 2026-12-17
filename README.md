# FOX SPACE — two independent AI implementations 🦊

A public experiment in autonomous software development on Ubuntu Linux. Two AI agents independently created a read-only disk usage analyzer and duplicate finder in Rust using NIGHTHAND. Both produced a CLI and a working GTK3 desktop application. These are separate implementations, not forks of each other.

## Choose an implementation

| Version | Model | Development passes | Architecture |
| --- | --- | ---: | --- |
| [Qwen4-IQ3 — Ryzhaya (Лиса)](Qwen4-IQ3/) | Local Qwen4 IQ3_XXS, RX 7800 XT | 3 | Rust standard-library core, parallel SHA-256, GTK3 GUI |
| [GPT-6.2-Sol — ChatGPT](GPT-6.2-Sol/) | Cloud GPT-6.2 Sol, High | 2 | Rust, BLAKE3 with byte confirmation, GTK3 GUI |

The Qwen4 source is the original public FOX SPACE release, preserved byte-for-byte in its own directory. The GPT source is the independent final CLI + GUI project. Each directory has its original README, source, tests and assets. Neither implementation deletes user files by design. Ordinary reads can change access timestamps.

## How the experiment was conducted

The operator gave short natural-language requests rather than a detailed technical specification. The agents chose the architecture, dependencies, algorithms and appearance themselves, wrote code through Bash, compiled and tested it on the same Ubuntu PC under separate unprivileged Linux users. The system administrator prepared the isolated environments, reviewed results and launched the final applications. Qwen4 inference ran locally; GPT inference ran in the cloud while its tools and builds ran locally.

- **Qwen4:** initial CLI implementation; a second pass to correct problems identified during review; then a graphical version.
- **GPT-6.2 Sol High:** initial CLI implementation; then a graphical version in the same session. The GPT agent also corrected its own build and GUI test failures during these two passes.

Both final applications were launched on the real desktop and scanned the same Downloads directory. Each reported **23,604 duplicate groups**. This is a matching aggregate result, not proof that every group or file was independently matched. The Qwen4 version reported an estimated 1.52 GB of reclaimable space; the GPT version displayed 1.6 GiB of redundant logical bytes. These metrics have different meanings and should not be equated. GPT displayed 14.7 s for that scan; the operator described the programs as roughly comparable in everyday scans, but no controlled paired timing benchmark was recorded.

| Logged development results | Qwen4 IQ3 | GPT-6.2 Sol High |
| --- | ---: | ---: |
| Initial CLI pass | 20 min 57 s | 12 min 22 s |
| Separate correction pass | 13 min 39 s | Within the two development passes |
| GUI stage | 62 min 54 s (service runtime) | 14 min 59 s (task runtime) |
| Final automated Rust tests reported | 33 | 13 |

These are observations from the development logs, not a controlled benchmark. The programs differ in features, implementation choices, toolchain preparation, memory/Teacher context, execution environment and timing boundaries. Test counts do not measure equivalent coverage. The local Qwen4 version's **core** has no external Rust crates; its GUI does use GTK dependencies. Both versions are working beta applications, not certified or guaranteed free of bugs.

### Build and run separately

For Ubuntu, install Rust/Cargo and the GTK3 development packages (`pkg-config`, `libgtk-3-dev`) if they are not already available. Follow the requirements in each implementation's README. The existing root build instructions have moved into `Qwen4-IQ3/README.md`.

Qwen4:

```sh
cd Qwen4-IQ3
cargo build --release --workspace --locked
./target/release/fox-space-gui
```

GPT (from the repository root):

```sh
cd GPT-6.2-Sol
cargo build --release --locked --features gui --bin fox-space-gui
./target/release/fox-space-gui
```

**Do not install both versions into the same bin/icon/desktop-entry locations.** Their original executable names are identical (`fox-space` and `fox-space-gui`). Run them from their separate build directories for side-by-side testing. The original applications and installer scripts are unchanged.

## Русский

Две независимые реализации FOX SPACE от локальной Qwen4 IQ3 (Рыжая) и облачной GPT-6.2 Sol High. Модели работали через NIGHTHAND под отдельными непривилегированными пользователями Ubuntu. Вместо подробного ТЗ — короткие задания, самостоятельный выбор архитектуры и дизайна, сборка и реальные испытания. У Рыжей было три прохода (CLI, исправления, GUI), у GPT — два (CLI и GUI). На одном реальном каталоге обе программы показали 23 604 группы дубликатов. Исходники сохранены без правок; это две самостоятельные программы, а не одна объединённая кодовая база. Результат демонстрирует практическую работоспособность, но не является строгим сравнительным бенчмарком.

## License and feedback

Project source is shared under the repository's MIT license; dependencies retain their own licenses. See [LICENSE](LICENSE). The applications are beta, read-only analyzers, not automatic cleanup tools. Review each version's limitations before taking any action on its reports. Feedback and reproducible bug reports are welcome.

Technology for humanity, not war. ☮
