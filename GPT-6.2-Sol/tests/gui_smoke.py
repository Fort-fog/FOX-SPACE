#!/usr/bin/env python3
"""Exercise the Linux release in a real window (X11, AT-SPI and xdotool)."""

import argparse
import hashlib
import os
from pathlib import Path
import subprocess
import tempfile
import time

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi, GLib


def wait(find, description):
    until = time.monotonic() + 8
    while time.monotonic() < until:
        try:
            if value := find():
                return value
        except GLib.Error:
            pass  # The tree can change while a report replaces its widgets.
        time.sleep(0.04)
    raise AssertionError(f"Timed out: {description}")


def nodes(item):
    if item is not None:
        yield item
        for i in range(item.get_child_count()):
            yield from nodes(item.get_child_at_index(i))


def window(title):
    return next((child for app in nodes_of(Atspi.get_desktop(0))
                 for child in nodes_of(app) if child.get_name() == title), None)


def nodes_of(parent):
    return filter(None, (parent.get_child_at_index(i) for i in range(parent.get_child_count())))


def named(title, text, role=None):
    return next((node for node in nodes(window(title))
                 if node.get_name() == text and (role is None or node.get_role_name() == role)), None)


def key(*args):
    subprocess.run([os.environ.get("XDOTOOL", "xdotool"), *args], check=True,
                   stdout=subprocess.DEVNULL, timeout=5)


def click(node):
    rect = node.get_component_iface().get_extents(Atspi.CoordType.SCREEN)
    assert rect.width > 0 and rect.height > 0
    key("mousemove", str(rect.x + rect.width // 2), str(rect.y + rect.height // 2), "click", "1")


def focus(title):
    key("search", "--onlyvisible", "--name", f"^{title}$", "windowfocus", "--sync")


def enter_path(path, shortcut="ctrl+l"):
    key("key", shortcut)
    key("type", "--clearmodifiers", str(path))
    key("key", "Return")


def snapshot(folder):
    return {str(p.relative_to(folder)): (p.stat().st_ino, p.stat().st_mtime_ns,
             p.stat().st_mode, hashlib.sha256(p.read_bytes()).digest())
            for p in folder.rglob("*") if p.is_file()}


def run_checks(binary, preview):
    title = "FOX SPACE"
    picker = "Выберите каталог для FOX SPACE"
    with tempfile.TemporaryDirectory(prefix="fox-space-graphical-") as temp:
        root = Path(temp)
        folder = root / "Demo"
        media = folder / "Медиатека"
        backup = folder / "Резервная копия"
        denied = folder / "Недоступная папка"
        for path in (media, backup, denied):
            path.mkdir(parents=True)
        data = os.urandom(2 << 20)
        (media / "Северное сияние.mov").write_bytes(data)
        (backup / "Копия.mov").write_bytes(data)
        (backup / "Не копия.mov").write_bytes(data[:-1] + bytes([data[-1] ^ 255]))
        (media / "Заметки.txt").write_text("маленькая копия\n")
        (backup / "Архив заметок.txt").write_bytes((media / "Заметки.txt").read_bytes())
        with (media / "Разреженный образ.img").open("wb") as image:
            image.truncate(64 << 20)
        before = snapshot(folder)
        denied.chmod(0)

        log = root / "gtk.log"
        with log.open("wb") as stderr:
            env = dict(os.environ, NO_AT_BRIDGE="0", GTK_USE_PORTAL="0", GSETTINGS_BACKEND="memory",
                       GIO_USE_VFS="local", LC_ALL="C.UTF-8", GTK_CSD="1")
            app = subprocess.Popen([binary, root], env=env, stderr=stderr)
        try:
            def find(text, role=None):
                return wait(lambda: named(title, text, role), text)

            find("● Готово к анализу")
            focus(title)
            click(find("Выбрать…", "push button"))
            wait(lambda: window(picker), "folder picker is open")
            focus(picker)
            click(wait(lambda: named(picker, "Demo", "table cell"), "Demo in the folder picker"))
            click(wait(lambda: named(picker, "Выбрать", "push button"), "picker confirmation"))
            wait(lambda: window(picker) is None, "folder picker accepts the location")
            focus(title)
            click(find("Сканировать", "push button"))
            expected = "● Неполный отчёт" if os.geteuid() != 0 else "● Анализ завершён"
            find(expected)
            find(f"Отчёт: {folder}")
            if os.geteuid() != 0:
                click(find("Предупреждения", "push button"))
                find(str(denied))
            denied.chmod(0o700)
            click(find("Обзор", "push button"))
            click(find("Сканировать", "push button"))
            find("● Анализ завершён")
            find("Крупнейшие папки")
            if preview:
                import_image(preview)
            click(find("Место на диске", "push button"))
            find("Крупнейшие файлы")
            find("Медиатека/Разреженный образ.img")
            click(find("Дубликаты", "push button"))
            find("Подтверждённые совпадения")
            group = wait(lambda: next((node for node in nodes(window(title))
                                       if node.get_name().startswith("Группа 01:")), None),
                         "first duplicated group")
            rect = group.get_component_iface().get_extents(Atspi.CoordType.SCREEN)
            key("mousemove", str(rect.x + 14), str(rect.y + 13), "click", "1")
            def expanded():
                for node in nodes(window(title)):
                    if node.get_role_name() == "text" and node.get_text_iface() is not None:
                        text = Atspi.Text.get_text(node, 0, -1)
                        if "Копия.mov" in text and "Северное сияние.mov" in text:
                            return text
            assert "Не копия.mov" not in wait(expanded, "expanded duplicate group")
            assert snapshot(folder) == before
            print("OK: folder picker, incomplete scan, ratings, duplicate paths and unchanged files", flush=True)

            enter_path(root / "missing")
            find("● Ошибка")
            find(f"Отчёт: {folder}")
            slow = root / "slow"
            slow.mkdir()
            for name in ("a", "b"):
                with (slow / name).open("wb") as image:
                    image.truncate(16 << 30)
            enter_path(slow)
            find("● Сканирование")
            key("key", "Escape")
            find("Сканирование отменено")
            find(f"Отчёт: {folder}")
            click(find("Close", "push button"))
            assert app.wait(timeout=5) == 0
            assert not log.read_bytes(), log.read_text()
            print("OK: invalid path, cancel, stale-result labeling and clean shutdown", flush=True)
        except Exception:
            for title_for_dump in (title, picker):
                for node in nodes(window(title_for_dump)):
                    print(node.get_role_name(), node.get_name())
            print(log.read_text())
            raise
        finally:
            denied.chmod(0o700)
            if app.poll() is None:
                app.terminate()
                app.wait(timeout=5)


def import_image(preview):
    """Optional PNG of the report; uses ImageMagick only when requested."""
    tool = os.environ.get("XDOTOOL", "xdotool")
    reply = subprocess.check_output([tool, "search", "--onlyvisible", "--name", "^FOX SPACE$"], text=True)
    wid, = reply.split()
    subprocess.run(["import", "-window", wid, str(preview)], check=True, timeout=5)


if __name__ == "__main__":
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("--binary", type=Path, default=Path("target/release/fox-space-gui"))
    args.add_argument("--preview", type=Path)
    options = args.parse_args()
    run_checks(options.binary.resolve(), options.preview)
