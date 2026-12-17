use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};
use fox_space::Mode;

#[derive(Parser)]
#[command(
    name = "fox-space",
    version,
    about = "FOX SPACE · Анализ места и поиск дубликатов без изменения файлов",
    after_help = "Без команды запускается `all .`. Справка по режиму: fox-space <КОМАНДА> --help."
)]
pub struct Cli {
    #[command(subcommand)]
    command: Option<Command>,

    /// Максимум строк в каждом списке и групп дубликатов (0 — только итоги)
    #[arg(long, global = true, default_value_t = 10, value_name = "N")]
    pub top: usize,

    /// Вывести отчёт в JSON вместо текста
    #[arg(long, global = true)]
    pub json: bool,

    /// Цвет в текстовом отчёте
    #[arg(long, global = true, value_enum, default_value_t = Color::Auto)]
    pub color: Color,
}

#[derive(Subcommand)]
enum Command {
    /// Проанализировать место и найти дубликаты за один обход
    All(MatchOptions),
    /// Показать занятое место, не читая содержимое файлов
    Space(ScanOptions),
    /// Найти файлы с побайтно одинаковым содержимым
    Duplicates(MatchOptions),
}

#[derive(Args)]
struct MatchOptions {
    #[command(flatten)]
    scan: ScanOptions,

    /// Минимальный размер дубликатов: целое число в байтах или с суффиксом KiB, MiB, GiB, TiB
    #[arg(long, default_value = "0", value_name = "РАЗМЕР", value_parser = parse_size)]
    min_size: u64,
}

#[derive(Args)]
pub struct ScanOptions {
    /// Начальный каталог
    #[arg(default_value = ".", value_name = "КАТАЛОГ")]
    pub path: PathBuf,

    /// Не заходить на файловые системы с другим идентификатором устройства
    #[arg(long)]
    pub one_file_system: bool,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Color {
    Auto,
    Always,
    Never,
}

impl Cli {
    pub fn into_options(self) -> (Mode, ScanOptions, u64) {
        match self.command {
            Some(Command::All(options)) => (Mode::All, options.scan, options.min_size),
            Some(Command::Space(scan)) => (Mode::Space, scan, 0),
            Some(Command::Duplicates(options)) => {
                (Mode::Duplicates, options.scan, options.min_size)
            }
            None => (
                Mode::All,
                ScanOptions {
                    path: PathBuf::from("."),
                    one_file_system: false,
                },
                0,
            ),
        }
    }
}

fn parse_size(input: &str) -> Result<u64, &'static str> {
    let index = input.bytes().take_while(u8::is_ascii_digit).count();
    let (number, unit) = input.split_at(index);
    let factor = match unit.to_ascii_lowercase().as_str() {
        "" | "b" => 1,
        "kib" => 1 << 10,
        "mib" => 1 << 20,
        "gib" => 1 << 30,
        "tib" => 1 << 40,
        _ => return Err("ожидается размер в байтах или с суффиксом KiB, MiB, GiB, TiB"),
    };
    number
        .parse::<u64>()
        .ok()
        .and_then(|n| n.checked_mul(factor))
        .ok_or("ожидается неотрицательное целое число; размер не должен превышать u64")
}
