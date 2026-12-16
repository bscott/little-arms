#include "terminal_item.h"

#include <QGuiApplication>
#include <QInputMethodEvent>
#include <QJsonDocument>
#include <QJsonObject>
#include <QKeyEvent>
#include <QQuickWindow>
#include <QWheelEvent>
#include <cassert>

int main(int argc, char **argv)
{
    QGuiApplication app(argc, argv);
    QQuickWindow window;
    TerminalItem item(window.contentItem());
    item.setBlockId("terminal-test");
    item.setSize({item.cellWidth() * 20, item.cellHeight() * 9});
    auto core = TerminalCore::find(item.blockId());
    assert(ghostty_terminal_new(nullptr, &core->terminal, 20, 9) == GHOSTTY_SUCCESS);
    const auto write = [&](const QByteArray &bytes) {
        ghostty_terminal_vt_write(core->terminal, reinterpret_cast<const uint8_t *>(bytes.constData()), bytes.size());
    };
    const auto offset = [&] {
        GhosttyTerminalScrollbar bar{};
        assert(ghostty_terminal_get(core->terminal, GHOSTTY_TERMINAL_DATA_SCROLLBAR, &bar) == GHOSTTY_SUCCESS);
        return bar.offset;
    };
    item.scrollLines(-1);
    item.scrollPages(1.25);
    assert(offset() == 0);
    write(QByteArray("line\r\n").repeated(40));
    const auto end = offset();
    assert(end > 10);
    item.scrollPages(-0.5);
    assert(offset() == end - 4);
    item.scrollLines(2);
    assert(offset() == end - 2);
    item.scrollToTop();
    assert(offset() == 0);
    item.scrollPages(0.5);
    assert(offset() == 4);
    item.scrollLines(-1e30);
    assert(offset() == 0);
    item.scrollToBottom();
    assert(offset() == end);

    GhosttySelection selection{};
    GhosttyPoint p{};
    p.tag = GHOSTTY_POINT_TAG_VIEWPORT;
    assert(ghostty_terminal_grid_ref(core->terminal, p, &selection.start) == GHOSTTY_SUCCESS);
    p.value.coordinate.x = 2;
    assert(ghostty_terminal_grid_ref(core->terminal, p, &selection.end) == GHOSTTY_SUCCESS);
    assert(ghostty_terminal_set(core->terminal, GHOSTTY_TERMINAL_OPT_SELECTION, &selection) == GHOSTTY_SUCCESS);
    assert(item.hasSelection());
    const auto wheel = [&](QPoint delta, Qt::ScrollPhase phase) {
        QWheelEvent e({}, {}, delta, {}, {}, {}, phase, false);
        QGuiApplication::sendEvent(&item, &e);
    };
    wheel({0, 40}, Qt::ScrollUpdate);
    assert(item.hasSelection());
    write("\x1b[?1000h");
    bool forwarded = false;
    QObject::connect(&item, &TerminalItem::wheelInput, [&] { forwarded = true; });
    wheel({0, 40}, Qt::ScrollUpdate);
    assert(forwarded && !item.hasSelection());
    write("\x1b[?1000l");
    int swipes = 0;
    QObject::connect(&item, &TerminalItem::sideSwipe, [&](bool right, bool alt) {
        assert(right && !alt);
        ++swipes;
    });
    wheel({}, Qt::ScrollBegin);
    wheel({65, 0}, Qt::ScrollUpdate);
    wheel({65, 0}, Qt::ScrollUpdate);
    wheel({145, 0}, Qt::ScrollUpdate);
    wheel({}, Qt::ScrollEnd);
    assert(swipes == 1);

    QStringList sent;
    QObject::connect(&item, &TerminalItem::keyInput, [&](const QString &payload) {
        const auto key = QJsonDocument::fromJson(payload.toUtf8()).object();
        sent << key["mods"].toString() + "/" + key["key"].toString();
    });
    QObject::connect(&item, &TerminalItem::textInput, [&](const QString &text) { sent << text; });
    QKeyEvent accent(QEvent::KeyPress, Qt::Key_Dead_Grave, Qt::NoModifier);
    QKeyEvent composed(QEvent::KeyPress, Qt::Key_E, Qt::NoModifier, "è");
    QGuiApplication::sendEvent(&item, &accent);
    QGuiApplication::sendEvent(&item, &composed);
    QInputMethodEvent preedit("に", {});
    QGuiApplication::sendEvent(&item, &preedit);
    QInputMethodEvent commit;
    commit.setCommitString("日本語");
    QGuiApplication::sendEvent(&item, &commit);
    QInputMethodEvent replacement;
    replacement.setCommitString("à", -1, 1);
    QGuiApplication::sendEvent(&item, &replacement);
    QKeyEvent enter(QEvent::KeyPress, Qt::Key_Enter, Qt::KeypadModifier | Qt::ShiftModifier, "\r");
    QGuiApplication::sendEvent(&item, &enter);
    assert(sent == QStringList({"è", "日本語", "/backspace", "à", "shift/numpad_enter"}));

    sent.clear();
    const auto press = [&](int key, Qt::KeyboardModifiers mods = Qt::NoModifier) {
        QKeyEvent down(QEvent::KeyPress, key, mods);
        QGuiApplication::sendEvent(&item, &down);
        QKeyEvent up(QEvent::KeyRelease, key, mods);
        QGuiApplication::sendEvent(&item, &up);
    };
    write("abcde\r\nfghij\r");
    item.scrollToBottom();
    const auto live = offset();
    assert(item.enterCopyMode());
    press(Qt::Key_Right, Qt::ShiftModifier);
    assert(item.hasSelection());
    press(Qt::Key_Left);
    assert(!item.hasSelection());
    press(Qt::Key_V);
    press(Qt::Key_L);
    press(Qt::Key_Right, Qt::ShiftModifier);
    press(Qt::Key_O);
    press(Qt::Key_Right);
    press(Qt::Key_Y);
    assert(!item.copyMode() && !item.hasSelection());
    assert(item.clipboardText() == "gh");
    assert(item.enterCopyMode());
    press(Qt::Key_V, Qt::ControlModifier);
    press(Qt::Key_Up);
    press(Qt::Key_Right);
    press(Qt::Key_Return);
    assert(item.clipboardText() == "ab\nfg");
    assert(item.enterCopyMode());
    press(Qt::Key_End, Qt::ShiftModifier);
    write("\nmore output");
    item.onOutput();
    press(Qt::Key_Return);
    assert(item.clipboardText() == "fghij");
    assert(offset() == live + 1);
    item.scrollLines(-5);
    const auto beforeCopy = offset();
    assert(item.enterCopyMode());
    press(Qt::Key_PageUp);
    assert(offset() == beforeCopy - 8);
    press(Qt::Key_G);
    assert(offset() == 0);
    press(Qt::Key_G, Qt::ShiftModifier);
    assert(offset() == live + 1);
    write("\x1b[?1000h");
    forwarded = false;
    wheel({0, 40}, Qt::ScrollUpdate);
    assert(!forwarded);
    write("\x1b[?1000l");
    QGuiApplication::sendEvent(&item, &commit);
    press(Qt::Key_Escape);
    assert(offset() == beforeCopy && !item.copyMode() && sent.isEmpty());
    item.scrollToBottom();

    // Inverse spaces expose the foreground as a solid rectangle, so these
    // assertions are independent of the font and glyph rasterizer.
    write("\x1b[2J\x1b[H\x1b]4;1;#cc0000;9;#ff5555\x07"
          "\x1b[7;31m \x1b[1m \x1b[38;2;10;20;30m \x1b[0m\x1b]12;#ffff00\x07");
    window.resize(item.size().toSize());
    item.setCursorStyleForced(true);
    item.setCursorStyle("bar");
    item.setCursorBlinkSpeed("off");
    item.setActive(true);
    item.forceActiveFocus();
    window.show();
    app.processEvents();
    auto frame = window.grabWindow();
    const int w = int(item.cellWidth()), y = int(item.cellHeight() / 2);
    assert(frame.pixelColor(1, y) == QColor(0xcc, 0, 0));
    assert(frame.pixelColor(w + 1, y) == QColor(0xcc, 0, 0));
    assert(item.setProperty("boldBright", true));
    assert(item.setProperty("cursorThickness", 3.0));
    frame = window.grabWindow();
    assert(frame.pixelColor(1, y) == QColor(0xcc, 0, 0));
    assert(frame.pixelColor(w + 1, y) == QColor(0xff, 0x55, 0x55));
    assert(frame.pixelColor(2 * w + 1, y) == QColor(10, 20, 30));
    assert(frame.pixelColor(3 * w + 2, y) == QColor(Qt::yellow));
    assert(frame.pixelColor(3 * w + 3, y) != QColor(Qt::yellow));
    item.setCursorColor(Qt::cyan);
    write("\x1b]112\x07");
    item.onOutput();
    frame = window.grabWindow();
    assert(frame.pixelColor(3 * w + 2, y) == QColor(Qt::cyan));
    write("\x1b]12;#1a1b26\x07");
    item.onOutput();
    frame = window.grabWindow();
    assert(frame.pixelColor(3 * w + 2, y) != frame.pixelColor(3 * w + 3, y));
    write("\x1b]12;#ffff00\x07");
    write("\x1b[?25l");
    assert(item.enterCopyMode());
    press(Qt::Key_Right);
    frame = window.grabWindow();
    assert(frame.pixelColor(4 * w + 2, y) == QColor(Qt::yellow));
    press(Qt::Key_Q);
    frame = window.grabWindow();
    assert(frame.pixelColor(4 * w + 2, y) != QColor(Qt::yellow));
    assert(item.scrollSize() > 0 && item.scrollSize() < 1);
    item.scrollToPosition(0.25);
    window.grabWindow();
    assert(std::abs(item.scrollPosition() - 0.25) <= item.scrollSize() / 9);
    item.scrollToPosition(1);
    window.grabWindow();
    assert(qFuzzyCompare(item.scrollPosition() + item.scrollSize(), 1.0));
}
