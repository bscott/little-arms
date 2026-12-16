#include "terminal_item.h"
#include "kitty_images.h"
#include "link_detect.h"
#include "xkb_keymap.h"

#include <QClipboard>
#include <QFontMetricsF>
#include <QGuiApplication>
#include <QInputMethodEvent>
#include <QJsonDocument>
#include <QJsonObject>
#include <QKeyEvent>
#include <QQuickWindow>
#include <QSGFlatColorMaterial>
#include <QSGGeometryNode>
#include <QSGNode>
#include <QSGRectangleNode>
#include <QSGTextNode>
#include <QStyleHints>
#include <QTextLayout>
#include <QHoverEvent>
#include <QMouseEvent>
#include <QWheelEvent>

#include <algorithm>
#include <chrono>
#include <cstdlib>
#include <cmath>
#include <cstring>
#include <optional>
#include <string_view>

#include <xkbcommon/xkbcommon-keysyms.h>

using namespace Qt::StringLiterals;

namespace {

// evdev keycodes to the W3C KeyboardEvent.code names Rex uses (snake_case).
const char *physicalKeyName(quint32 evdev)
{
    static const QHash<quint32, const char *> table = {
        {1, "escape"},       {2, "digit_1"},      {3, "digit_2"},       {4, "digit_3"},
        {5, "digit_4"},      {6, "digit_5"},      {7, "digit_6"},       {8, "digit_7"},
        {9, "digit_8"},      {10, "digit_9"},     {11, "digit_0"},      {12, "minus"},
        {13, "equal"},       {14, "backspace"},   {15, "tab"},          {16, "key_q"},
        {17, "key_w"},       {18, "key_e"},       {19, "key_r"},        {20, "key_t"},
        {21, "key_y"},       {22, "key_u"},       {23, "key_i"},        {24, "key_o"},
        {25, "key_p"},       {26, "bracket_left"},{27, "bracket_right"},{28, "enter"},
        {29, "control_left"},{30, "key_a"},       {31, "key_s"},        {32, "key_d"},
        {33, "key_f"},       {34, "key_g"},       {35, "key_h"},        {36, "key_j"},
        {37, "key_k"},       {38, "key_l"},       {39, "semicolon"},    {40, "quote"},
        {41, "backquote"},   {42, "shift_left"},  {43, "backslash"},    {44, "key_z"},
        {45, "key_x"},       {46, "key_c"},       {47, "key_v"},        {48, "key_b"},
        {49, "key_n"},       {50, "key_m"},       {51, "comma"},        {52, "period"},
        {53, "slash"},       {54, "shift_right"}, {55, "numpad_multiply"}, {56, "alt_left"},
        {57, "space"},       {58, "caps_lock"},   {59, "f1"},           {60, "f2"},
        {61, "f3"},          {62, "f4"},          {63, "f5"},           {64, "f6"},
        {65, "f7"},          {66, "f8"},          {67, "f9"},           {68, "f10"},
        {69, "num_lock"},    {70, "scroll_lock"}, {71, "numpad_7"},     {72, "numpad_8"},
        {73, "numpad_9"},    {74, "numpad_subtract"}, {75, "numpad_4"}, {76, "numpad_5"},
        {77, "numpad_6"},    {78, "numpad_add"},  {79, "numpad_1"},     {80, "numpad_2"},
        {81, "numpad_3"},    {82, "numpad_0"},    {83, "numpad_decimal"}, {86, "intl_backslash"},
        {87, "f11"},         {88, "f12"},         {89, "intl_ro"},      {96, "numpad_enter"},
        {97, "control_right"}, {98, "numpad_divide"}, {99, "print_screen"}, {100, "alt_right"}, {102, "home"},
        {103, "arrow_up"},   {104, "page_up"},    {105, "arrow_left"},  {106, "arrow_right"},
        {107, "end"},        {108, "arrow_down"}, {109, "page_down"},   {110, "insert"},
        {111, "delete"},     {113, "audio_volume_mute"}, {114, "audio_volume_down"},
        {115, "audio_volume_up"}, {117, "numpad_equal"}, {119, "pause"}, {125, "meta_left"},
        {124, "intl_yen"},   {126, "meta_right"}, {127, "context_menu"},
    };
    return table.value(evdev, "unidentified");
}

// The character a key types with no modifiers on a US layout, for keys
// whose QKeyEvent text is a control character or shifted symbol.
uint32_t usUnshifted(quint32 evdev)
{
    static const char row1[] = "1234567890-=";
    static const char qrow[] = "qwertyuiop[]";
    static const char arow[] = "asdfghjkl;'`";
    static const char zrow[] = "\\zxcvbnm,./";
    if (evdev >= 2 && evdev <= 13) return uint32_t(row1[evdev - 2]);
    if (evdev >= 16 && evdev <= 27) return uint32_t(qrow[evdev - 16]);
    if (evdev >= 30 && evdev <= 41) return uint32_t(arow[evdev - 30]);
    if (evdev >= 43 && evdev <= 53) return uint32_t(zrow[evdev - 43]);
    if (evdev == 57) return ' ';
    // The ISO key beside left Shift, which types < on a pc105 US keymap.
    if (evdev == 86) return '<';
    return 0;
}

// Whether a key types a character on some layout: the US table's keys,
// plus the international keys it has no character for (JIS Ro and Yen).
bool typesCharacter(quint32 evdev)
{
    return usUnshifted(evdev) != 0 || evdev == 89 || evdev == 124;
}

// Whether a key with a known name never types a character on a real
// keyboard: Escape, Tab, Enter, the modifiers, F-keys, arrows and the like.
// Text from one means a virtual keymap (wtype hands out keycodes from 1).
bool neverTypesCharacter(quint32 evdev)
{
    const char *name = physicalKeyName(evdev);
    return !typesCharacter(evdev) && std::strcmp(name, "unidentified") != 0
        && std::strncmp(name, "numpad_", 7) != 0;
}

// The Rex key name for a key whose meaning comes from Qt's logical key,
// for when the scancode can't be trusted (virtual keyboards, odd keymaps).
const char *logicalKeyName(int key)
{
    switch (key) {
    case Qt::Key_Escape: return "escape";
    case Qt::Key_Return: return "enter";
    case Qt::Key_Enter: return "numpad_enter";
    case Qt::Key_Tab: case Qt::Key_Backtab: return "tab";
    case Qt::Key_Backspace: return "backspace";
    case Qt::Key_Delete: return "delete";
    case Qt::Key_Insert: return "insert";
    case Qt::Key_Home: return "home";
    case Qt::Key_End: return "end";
    case Qt::Key_PageUp: return "page_up";
    case Qt::Key_PageDown: return "page_down";
    case Qt::Key_Left: return "arrow_left";
    case Qt::Key_Right: return "arrow_right";
    case Qt::Key_Up: return "arrow_up";
    case Qt::Key_Down: return "arrow_down";
    case Qt::Key_Space: return "space";
    case Qt::Key_Shift: return "shift_left";
    case Qt::Key_Control: return "control_left";
    case Qt::Key_Alt: return "alt_left";
    case Qt::Key_Meta: case Qt::Key_Super_L: return "meta_left";
    case Qt::Key_Super_R: return "meta_right";
    case Qt::Key_CapsLock: return "caps_lock";
    case Qt::Key_Menu: return "context_menu";
    }
    if (key >= Qt::Key_F1 && key <= Qt::Key_F25) {
        static const char *f[] = {"f1","f2","f3","f4","f5","f6","f7","f8","f9","f10","f11","f12","f13",
                                  "f14","f15","f16","f17","f18","f19","f20","f21","f22","f23","f24","f25"};
        return f[key - Qt::Key_F1];
    }
    return nullptr;
}

// The Rex key name for a modifier keysym that says its side, which Qt's
// logical key doesn't: Control_R is control_right.
const char *sidedModifierName(uint32_t keysym)
{
    switch (keysym) {
    case XKB_KEY_Shift_L: return "shift_left";
    case XKB_KEY_Shift_R: return "shift_right";
    case XKB_KEY_Control_L: return "control_left";
    case XKB_KEY_Control_R: return "control_right";
    case XKB_KEY_Alt_L: return "alt_left";
    case XKB_KEY_Alt_R: return "alt_right";
    case XKB_KEY_Super_L: return "meta_left";
    case XKB_KEY_Super_R: return "meta_right";
    default: return nullptr;
    }
}

// Whether two key names are the same key but for its side: control_left
// and control_right are, escape and caps_lock aren't.
bool sameKeyKind(const char *a, const char *b)
{
    // Only modifiers come in sides that name the same key: arrow_left and
    // arrow_right are different keys, and a layout that swaps them must
    // send the one it made.
    const auto base = [](std::string_view n) {
        for (const std::string_view side : {"_left", "_right"}) {
            if (n.size() > side.size() && n.substr(n.size() - side.size()) == side) {
                const std::string_view stem = n.substr(0, n.size() - side.size());
                for (const std::string_view mod : {"control", "shift", "alt", "meta", "super", "hyper"})
                    if (stem == mod)
                        return stem;
            }
        }
        return n;
    };
    return base(a) == base(b);
}

// The Rex key name for a keypad key (Qt::KeypadModifier set), from what it
// typed: with Num Lock off, the keypad's 1 is End and its . is Delete.
const char *keypadKeyName(int key)
{
    switch (key) {
    case Qt::Key_0: return "numpad_0";
    case Qt::Key_1: return "numpad_1";
    case Qt::Key_2: return "numpad_2";
    case Qt::Key_3: return "numpad_3";
    case Qt::Key_4: return "numpad_4";
    case Qt::Key_5: return "numpad_5";
    case Qt::Key_6: return "numpad_6";
    case Qt::Key_7: return "numpad_7";
    case Qt::Key_8: return "numpad_8";
    case Qt::Key_9: return "numpad_9";
    case Qt::Key_Period: return "numpad_decimal";
    // KP_Separator, the keypad's comma on layouts like German.
    case Qt::Key_Comma: return "numpad_separator";
    case Qt::Key_Plus: return "numpad_add";
    case Qt::Key_Minus: return "numpad_subtract";
    case Qt::Key_Asterisk: return "numpad_multiply";
    case Qt::Key_Slash: return "numpad_divide";
    case Qt::Key_Equal: return "numpad_equal";
    case Qt::Key_Enter: case Qt::Key_Return: return "numpad_enter";
    case Qt::Key_Home: return "numpad_home";
    case Qt::Key_End: return "numpad_end";
    case Qt::Key_Up: return "numpad_up";
    case Qt::Key_Down: return "numpad_down";
    case Qt::Key_Left: return "numpad_left";
    case Qt::Key_Right: return "numpad_right";
    case Qt::Key_PageUp: return "numpad_page_up";
    case Qt::Key_PageDown: return "numpad_page_down";
    case Qt::Key_Insert: return "numpad_insert";
    case Qt::Key_Delete: return "numpad_delete";
    case Qt::Key_Clear: return "numpad_begin";
    }
    return nullptr;
}

// The US-layout key that types `c`, with or without shift.
const char *keyForChar(char32_t c)
{
    static const QHash<char32_t, const char *> table = [] {
        QHash<char32_t, const char *> t;
        static const char *letters[] = {"key_a","key_b","key_c","key_d","key_e","key_f","key_g","key_h","key_i",
                                        "key_j","key_k","key_l","key_m","key_n","key_o","key_p","key_q","key_r",
                                        "key_s","key_t","key_u","key_v","key_w","key_x","key_y","key_z"};
        for (int i = 0; i < 26; ++i) {
            t.insert(char32_t('a' + i), letters[i]);
            t.insert(char32_t('A' + i), letters[i]);
        }
        static const char *digits[] = {"digit_0","digit_1","digit_2","digit_3","digit_4","digit_5","digit_6",
                                       "digit_7","digit_8","digit_9"};
        const char *shiftedDigits = ")!@#$%^&*(";
        for (int i = 0; i < 10; ++i) {
            t.insert(char32_t('0' + i), digits[i]);
            t.insert(char32_t(shiftedDigits[i]), digits[i]);
        }
        const struct { char a, b; const char *name; } punct[] = {
            {'-', '_', "minus"}, {'=', '+', "equal"}, {'[', '{', "bracket_left"}, {']', '}', "bracket_right"},
            {'\\', '|', "backslash"}, {';', ':', "semicolon"}, {'\'', '"', "quote"}, {'`', '~', "backquote"},
            {',', '<', "comma"}, {'.', '>', "period"}, {'/', '?', "slash"}, {' ', ' ', "space"},
        };
        for (const auto &p : punct) {
            t.insert(char32_t(p.a), p.name);
            t.insert(char32_t(p.b), p.name);
        }
        return t;
    }();
    return table.value(c, "unidentified");
}

// Rex's mods string: the names joined with + in its order, the locks
// after the held keys.
QString modsString(Qt::KeyboardModifiers m, bool capsLock = false, bool numLock = false)
{
    QStringList parts;
    if (m & Qt::ShiftModifier) parts << QStringLiteral("shift");
    if (m & Qt::ControlModifier) parts << QStringLiteral("ctrl");
    if (m & Qt::AltModifier) parts << QStringLiteral("alt");
    if (m & Qt::MetaModifier) parts << QStringLiteral("super");
    if (capsLock) parts << QStringLiteral("caps_lock");
    if (numLock) parts << QStringLiteral("num_lock");
    return parts.join(u'+');
}

QColor toQColor(const GhosttyColorRgb &c)
{
    return QColor(c.r, c.g, c.b);
}

// WCAG relative luminance and contrast ratio.
qreal luminance(const QColor &c)
{
    const auto lin = [](qreal v) { return v <= 0.03928 ? v / 12.92 : std::pow((v + 0.055) / 1.055, 2.4); };
    return 0.2126 * lin(c.redF()) + 0.7152 * lin(c.greenF()) + 0.0722 * lin(c.blueF());
}

qreal contrast(const QColor &a, const QColor &b)
{
    const qreal x = luminance(a), y = luminance(b);
    return (std::max(x, y) + 0.05) / (std::min(x, y) + 0.05);
}

// `fg` if it reads on `bg`, else `fallback` if that does, else black or
// white, whichever stands out more.
QColor readableOn(const QColor &fg, const QColor &bg, const QColor &fallback)
{
    if (contrast(fg, bg) >= 3.0)
        return fg;
    if (fallback.isValid() && contrast(fallback, bg) >= 3.0)
        return fallback;
    return contrast(Qt::black, bg) > contrast(Qt::white, bg) ? QColor(Qt::black) : QColor(Qt::white);
}

bool isGraphicsElement(char32_t cp)
{
    // Match Ghostty's contrast exemptions: box drawing and block elements,
    // Powerline, and Symbols for Legacy Computing (including Supplement).
    return (cp >= 0x2500 && cp <= 0x259F)
        || (cp >= 0xE0B0 && cp <= 0xE0D7)
        || (cp >= 0x1FB00 && cp <= 0x1FBFF)
        || (cp >= 0x1CC00 && cp <= 0x1CEBF);
}

struct GridSize {
    uint16_t cols = 0;
    uint16_t rows = 0;
};

GridSize gridSize(GhosttyTerminal t)
{
    GridSize g;
    ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_COLS, &g.cols);
    ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_ROWS, &g.rows);
    return g;
}

uint64_t monotonicNs()
{
    return uint64_t(std::chrono::duration_cast<std::chrono::nanoseconds>(
                        std::chrono::steady_clock::now().time_since_epoch())
                        .count());
}

// The viewport cell under `pos` (item coordinates), clamped onto the grid.
bool viewportCell(GhosttyTerminal t, QPointF pos, qreal cellWidth, qreal cellHeight, GhosttyPointCoordinate &out)
{
    const GridSize g = gridSize(t);
    if (!g.cols || !g.rows)
        return false;
    out.x = uint16_t(std::clamp(int(std::floor(pos.x() / cellWidth)), 0, g.cols - 1));
    out.y = uint32_t(std::clamp(int(std::floor(pos.y() / cellHeight)), 0, g.rows - 1));
    return true;
}

bool viewportRef(GhosttyTerminal t, GhosttyPointCoordinate cell, GhosttyGridRef &out)
{
    GhosttyPoint p{};
    p.tag = GHOSTTY_POINT_TAG_VIEWPORT;
    p.value.coordinate = cell;
    out = {};
    return ghostty_terminal_grid_ref(t, p, &out) == GHOSTTY_SUCCESS;
}

GhosttySelectionGestureEvent gestureEvent(GhosttySelectionGestureEvent &event, GhosttySelectionGestureEventType type)
{
    if (!event && ghostty_selection_gesture_event_new(nullptr, &event, type) != GHOSTTY_SUCCESS)
        event = nullptr;
    return event;
}

// The selected text as plain text, wrapped lines joined and trailing
// spaces trimmed, as Ghostty copies it. Call with the core's mutex held.
QString selectedText(GhosttyTerminal t)
{
    GhosttySelection sel{};
    if (!t || ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_SELECTION, &sel) != GHOSTTY_SUCCESS)
        return {};
    GhosttyFormatter formatter = nullptr;
    if (ghostty_formatter_terminal_new(nullptr, &formatter, t) != GHOSTTY_SUCCESS)
        return {};
    const GhosttyFormatterFormat plain = GHOSTTY_FORMATTER_FORMAT_PLAIN;
    const bool on = true;
    ghostty_formatter_set(formatter, GHOSTTY_FORMATTER_OPT_EMIT, &plain);
    ghostty_formatter_set(formatter, GHOSTTY_FORMATTER_OPT_UNWRAP, &on);
    ghostty_formatter_set(formatter, GHOSTTY_FORMATTER_OPT_TRIM, &on);
    QString text;
    if (ghostty_formatter_set(formatter, GHOSTTY_FORMATTER_OPT_SELECTION, &sel) == GHOSTTY_SUCCESS) {
        uint8_t *buf = nullptr;
        size_t len = 0;
        if (ghostty_formatter_format_alloc(formatter, nullptr, &buf, &len) == GHOSTTY_SUCCESS) {
            text = QString::fromUtf8(reinterpret_cast<const char *>(buf), qsizetype(len));
            ghostty_free(nullptr, buf, len);
        }
    }
    ghostty_formatter_free(formatter);
    return text;
}

QString selectedText(TerminalCore *core)
{
    if (!core)
        return {};
    std::lock_guard lock(core->mutex);
    return selectedText(core->terminal);
}

void deleteChildren(QSGNode *node)
{
    while (QSGNode *child = node->firstChild()) {
        node->removeChildNode(child);
        delete child;
    }
}

void addRoundedRectNode(QSGNode *parent, const QRectF &r, qreal radius, const QColor &color)
{
    const qreal rad = std::min({radius, r.width() * 0.5, r.height() * 0.5});
    constexpr int kArcSteps = 4;
    constexpr int kTotal = 4 * (kArcSteps + 1);
    auto *geom = new QSGGeometry(QSGGeometry::defaultAttributes_Point2D(), kTotal + 2);
    geom->setDrawingMode(QSGGeometry::DrawTriangleFan);
    auto *pts = geom->vertexDataAsPoint2D();
    pts[0].set(float(r.center().x()), float(r.center().y()));
    const qreal cx[4] = {r.right() - rad, r.left() + rad, r.left() + rad, r.right() - rad};
    const qreal cy[4] = {r.bottom() - rad, r.bottom() - rad, r.top() + rad, r.top() + rad};
    const qreal a0[4] = {0.0, M_PI * 0.5, M_PI, M_PI * 1.5};
    int idx = 1;
    for (int corner = 0; corner < 4; ++corner) {
        for (int s = 0; s <= kArcSteps; ++s) {
            const qreal a = a0[corner] + (M_PI * 0.5) * (qreal(s) / qreal(kArcSteps));
            pts[idx++].set(float(cx[corner] + std::cos(a) * rad), float(cy[corner] + std::sin(a) * rad));
        }
    }
    pts[idx] = pts[1];
    auto *mat = new QSGFlatColorMaterial;
    mat->setColor(color);
    auto *node = new QSGGeometryNode;
    node->setGeometry(geom);
    node->setFlag(QSGNode::OwnsGeometry);
    node->setMaterial(mat);
    node->setFlag(QSGNode::OwnsMaterial);
    parent->appendChildNode(node);
}

struct CellStyle {
    QColor fg;
    bool bold = false;
    bool italic = false;
    int underline = 0; // a GHOSTTY_SGR_UNDERLINE_* style
    QColor underlineColor; // invalid: the text color
    bool strike = false;
    bool operator==(const CellStyle &o) const
    {
        return fg == o.fg && bold == o.bold && italic == o.italic && underline == o.underline
            && underlineColor == o.underlineColor && strike == o.strike;
    }
};

// What a row draws over some of its columns: a run of text shaped in one
// layout, or a blank cell's underline and strike.
struct Segment {
    int start = 0;
    int span = 0; // columns
    QString text;
    CellStyle style;
};

// Root layout: [0] background, [1] images under the text, [2] rows
// container, [3] images over the text, [4] link underline container,
// [5] cursor container.
//
// Every node that gets children after the first frame is an (identity)
// transform node. Qt's software renderer draws a newly added node with the
// state it saved for the node's parent, and saves none for a plain QSGNode:
// under one, new rows, images and the cursor would lose the item's
// position, clip and opacity and land at the window's corner.
struct RootNode : QSGTransformNode {
    QSGRectangleNode *background = nullptr;
    QSGTransformNode *imagesBelow = nullptr;
    QSGTransformNode *rows = nullptr;
    QSGTransformNode *imagesAbove = nullptr;
    KittyImages images;
    QSGTransformNode *links = nullptr;
    QSGTransformNode *cursor = nullptr;
    // Animation state belongs to this scene and is discarded with it.
    std::optional<QPointF> cursorTarget;
    QPointF cursorStart;
    QPointF cursorDrawn;
    std::chrono::steady_clock::time_point cursorMoved;
    std::vector<QSGTransformNode *> rowNodes;
    // Each row's segments, and the one covering each cell (or -1), for a
    // block cursor to redraw.
    std::vector<std::vector<Segment>> segments;
    std::vector<std::vector<int>> cellSegment;
    // Each cell's width in columns: 2 for a wide character, 0 for the
    // spacer after it (or before it, at a wrapped line's end).
    std::vector<std::vector<int>> cellColumns;
    // Each cell's drawn colors, for a cursor that must stand out on them.
    std::vector<std::vector<QColor>> cellBg;
    std::vector<std::vector<QColor>> cellFg;
};

} // namespace

namespace {
// A key the leader (or the paste question) consumed keeps repeating while
// held, and its repeats would land wherever the keyboard went next: a
// rename field it opened, a window shortcut. The whole application drops
// them until the key is released or pressed again.
class HeldKeyFilter : public QObject
{
public:
    using QObject::QObject;
    bool eventFilter(QObject *watched, QEvent *event) override
    {
        const QEvent::Type type = event->type();
        if (type != QEvent::KeyPress && type != QEvent::KeyRelease && type != QEvent::ShortcutOverride)
            return QObject::eventFilter(watched, event);
        auto *key = static_cast<QKeyEvent *>(event);
        // Escape or Enter pressed anywhere but a terminal dismisses or
        // confirms something (a sheet, a menu, a picker): held, its repeats
        // would confirm again or reach the terminal that gets the keyboard
        // next. They're dropped until it's released.
        if (type == QEvent::KeyPress && !key->isAutoRepeat()
            && (key->key() == Qt::Key_Escape || key->key() == Qt::Key_Return || key->key() == Qt::Key_Enter)
            && !qobject_cast<TerminalItem *>(QGuiApplication::focusObject())
            && !TerminalItem::isSwallowed(key)) {
            TerminalItem::s_swallowedKey = key->key();
            TerminalItem::s_swallowedScan = int(key->nativeScanCode());
        }
        // One held in a terminal whose repeats now arrive somewhere else (a
        // menu opened by a click meanwhile): dropped from here to release.
        if (type != QEvent::KeyRelease && key->isAutoRepeat()
            && (key->key() == Qt::Key_Escape || key->key() == Qt::Key_Return || key->key() == Qt::Key_Enter)
            && !qobject_cast<TerminalItem *>(QGuiApplication::focusObject())
            && !TerminalItem::isSwallowed(key)) {
            TerminalItem::s_swallowedKey = key->key();
            TerminalItem::s_swallowedScan = int(key->nativeScanCode());
        }
        if (!TerminalItem::isSwallowed(key))
            return QObject::eventFilter(watched, event);
        if (key->isAutoRepeat() && type != QEvent::KeyRelease) {
            // Taken, so no shortcut or item sees it.
            event->accept();
            return true;
        }
        // Only its release ends the hold: this filter sees every release in
        // the application, and the press that set the hold reaches several
        // receivers in turn, so a press can't be taken as a new one.
        if (!key->isAutoRepeat() && type == QEvent::KeyRelease)
            TerminalItem::clearSwallowed();
        return QObject::eventFilter(watched, event);
    }
};
}

// Ghostty follows each cell through incoming output, history pruning and
// reflow. Only take temporary, untracked snapshots while holding core->mutex.
struct TerminalItem::CopyMode {
    enum Selection { None, Shift, Character, Line, Rectangle } selection = None;
    GhosttyTrackedGridRef cursor = nullptr, anchor = nullptr, origin = nullptr;
    GhosttyTerminalScreen screen{};
    uint64_t serial = 0;
    bool atBottom = false;

    ~CopyMode()
    {
        ghostty_tracked_grid_ref_free(origin);
        ghostty_tracked_grid_ref_free(anchor);
        ghostty_tracked_grid_ref_free(cursor);
    }

    bool current(const TerminalCore &core) const
    {
        GhosttyTerminalScreen active{};
        return core.terminal && serial == core.terminalSerial
            && ghostty_terminal_get(core.terminal, GHOSTTY_TERMINAL_DATA_ACTIVE_SCREEN, &active) == GHOSTTY_SUCCESS
            && screen == active && ghostty_tracked_grid_ref_has_value(cursor);
    }

    void reveal(GhosttyTerminal t) const
    {
        GhosttyPointCoordinate pos{};
        GhosttyTerminalScrollbar bar{};
        if (ghostty_tracked_grid_ref_point(cursor, GHOSTTY_POINT_TAG_SCREEN, &pos) != GHOSTTY_SUCCESS
            || ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_SCROLLBAR, &bar) != GHOSTTY_SUCCESS || !bar.len)
            return;
        if (pos.y >= bar.offset && pos.y < bar.offset + bar.len)
            return;
        GhosttyTerminalScrollViewport v{};
        v.tag = GHOSTTY_TERMINAL_SCROLL_VIEWPORT_ROW;
        v.value.row = pos.y < bar.offset ? pos.y : pos.y + 1 - bar.len;
        ghostty_terminal_scroll_viewport(t, v);
    }

    void restore(TerminalCore &core) const
    {
        if (!current(core)) return;
        ghostty_terminal_set(core.terminal, GHOSTTY_TERMINAL_OPT_SELECTION, nullptr);
        GhosttyPointCoordinate pos{};
        GhosttyTerminalScrollViewport v{};
        v.tag = GHOSTTY_TERMINAL_SCROLL_VIEWPORT_BOTTOM;
        if (!atBottom && ghostty_tracked_grid_ref_point(origin, GHOSTTY_POINT_TAG_SCREEN, &pos) == GHOSTTY_SUCCESS) {
            v.tag = GHOSTTY_TERMINAL_SCROLL_VIEWPORT_ROW;
            v.value.row = pos.y;
        }
        ghostty_terminal_scroll_viewport(core.terminal, v);
    }
};

TerminalItem::TerminalItem(QQuickItem *parent)
    : QQuickItem(parent)
{
    setFlag(ItemHasContents);
    setFlag(ItemAcceptsInputMethod);
    setFlag(ItemIsFocusScope, false);
    static bool heldKeyFilter = false;
    if (!heldKeyFilter && qApp) {
        qApp->installEventFilter(new HeldKeyFilter(qApp));
        heldKeyFilter = true;
    }
    setAcceptedMouseButtons(Qt::LeftButton | Qt::MiddleButton | Qt::RightButton);
    // Any-event mouse tracking (mode 1003) wants motion with no button held.
    setAcceptHoverEvents(true);
    m_font.setFamily(QStringLiteral("monospace"));
    m_font.setPixelSize(14);
    m_font.setKerning(false);
    m_font.setStyleHint(QFont::Monospace);
    updateMetrics();
    // Ghostty's suggested pace: a row about every 15ms while held past an edge.
    m_autoscroll.setInterval(15);
    connect(&m_autoscroll, &QTimer::timeout, this, &TerminalItem::selectAutoscroll);
    m_focusReport.setSingleShot(true);
    m_focusReport.setInterval(0);
    connect(&m_focusReport, &QTimer::timeout, this, &TerminalItem::reportFocus);
    // Ghostty's blink: 600ms each way, and solid again on input.
    m_cursorBlink.setInterval(600);
    connect(&m_cursorBlink, &QTimer::timeout, this, [this] {
        m_blinkShown = !m_blinkShown;
        update();
    });
    connect(this, &TerminalItem::keyInput, this, &TerminalItem::resetCursorBlink);
    connect(this, &TerminalItem::textInput, this, &TerminalItem::resetCursorBlink);
    connect(this, &TerminalItem::pasteRequested, this, &TerminalItem::resetCursorBlink);
    connect(this, &TerminalItem::textStyleChanged, this, [this] {
        m_rebuildAll = true;
        update();
    });
    connect(this, &TerminalItem::cursorAppearanceChanged, this, &TerminalItem::update);
}

TerminalItem::~TerminalItem()
{
    releaseCore();
    for (GhosttySelectionGestureEvent e : {m_pressEvent, m_dragEvent, m_releaseEvent, m_tickEvent})
        ghostty_selection_gesture_event_free(e);
    if (m_rowCells) ghostty_render_state_row_cells_free(m_rowCells);
    if (m_rowIterator) ghostty_render_state_row_iterator_free(m_rowIterator);
    if (m_renderState) ghostty_render_state_free(m_renderState);
}

void TerminalItem::releaseCore()
{
    m_autoscroll.stop();
    m_selectDrag = SelectDrag::None;
    if (m_core) {
        {
            std::lock_guard lock(m_core->mutex);
            if (m_copy) {
                m_copy->restore(*m_core);
                m_copy.reset();
            }
            dropGestureLocked();
        }
        m_core->detach(this);
        TerminalCore::dropIfUnused(m_blockId, m_core.get());
        m_core.reset();
    }
}

void TerminalItem::setBlockId(const QString &id)
{
    if (id == m_blockId)
        return;
    leaveCopyMode();
    releaseCore();
    m_renderedSerial = 0;
    m_preedit.clear();
    m_deadKey = false;
    m_blockId = id;
    if (!id.isEmpty()) {
        m_core = TerminalCore::get(id);
        m_core->attach(this);
    }
    m_rebuildAll = true;
    // The new block's program hasn't heard about focus from us.
    m_focusReported = false;
    if (m_alternateScreen) {
        m_alternateScreen = false;
        emit alternateScreenChanged();
    }
    scheduleFocusReport();
    emit blockIdChanged();
    update();
}

bool TerminalItem::displaysConnection(const QString &token) const
{
    return m_core && m_core->hasSnapshotFor(token, m_renderedSerial);
}

void TerminalItem::setFontFamily(const QString &family)
{
    if (family == m_font.family())
        return;
    m_font.setFamily(family);
    updateMetrics();
    emit fontChanged();
}

void TerminalItem::setFontSize(qreal size)
{
    const int px = qMax(6, int(std::round(size)));
    if (px == m_font.pixelSize())
        return;
    m_font.setPixelSize(px);
    updateMetrics();
    emit fontChanged();
}

void TerminalItem::setFontStyle(const QString &style)
{
    if (style == m_fontStyle)
        return;
    m_fontStyle = style;
    m_font.setStyleName(style);
    if (style.isEmpty())
        m_font.setWeight(static_cast<QFont::Weight>(std::clamp(m_fontWeight, 100, 900)));
    updateMetrics();
    emit fontChanged();
}

void TerminalItem::setFontWeight(int weight)
{
    const int clamped = std::clamp(weight, 100, 900);
    if (clamped == m_fontWeight)
        return;
    m_fontWeight = clamped;
    if (m_fontStyle.isEmpty())
        m_font.setWeight(static_cast<QFont::Weight>(clamped));
    updateMetrics();
    emit fontChanged();
}

void TerminalItem::setLineHeightPercent(int pct)
{
    const int clamped = std::clamp(pct, -20, 50);
    if (clamped == m_lineHeightPercent)
        return;
    m_lineHeightPercent = clamped;
    updateMetrics();
    emit fontChanged();
}

void TerminalItem::setCharacterSpacing(qreal px)
{
    const qreal clamped = std::clamp(px, -2.0, 6.0);
    if (qFuzzyCompare(clamped + 10.0, m_characterSpacing + 10.0))
        return;
    m_characterSpacing = clamped;
    updateMetrics();
    emit fontChanged();
}

void TerminalItem::setAllowsLigatures(bool allow)
{
    if (allow == m_allowsLigatures)
        return;
    m_allowsLigatures = allow;
    const quint32 val = allow ? 1 : 0;
    m_font.setFeature(QFont::Tag("liga"), val);
    m_font.setFeature(QFont::Tag("calt"), val);
    m_rebuildAll = true;
    emit fontChanged();
    update();
}

void TerminalItem::setBoldItalic(const QString &mode)
{
    if (mode == m_boldItalic)
        return;
    m_boldItalic = mode;
    m_rebuildAll = true;
    emit fontChanged();
    update();
}

void TerminalItem::setFontSmoothing(bool smooth)
{
    if (smooth == m_fontSmoothing)
        return;
    m_fontSmoothing = smooth;
    m_font.setStyleStrategy(smooth ? QFont::PreferAntialias : QFont::NoAntialias);
    m_rebuildAll = true;
    emit fontChanged();
    update();
}

void TerminalItem::setImproveTextContrast(bool improve)
{
    if (improve == m_improveTextContrast)
        return;
    m_improveTextContrast = improve;
    m_rebuildAll = true;
    emit colorsChanged();
    update();
}

void TerminalItem::setForceThemePalette(bool force)
{
    if (force == m_forceThemePalette)
        return;
    m_forceThemePalette = force;
    m_rebuildAll = true;
    emit colorsChanged();
    update();
}

void TerminalItem::setCursorStyle(const QString &style)
{
    if (style == m_cursorStyle)
        return;
    m_cursorStyle = style;
    emit colorsChanged();
    update();
}

void TerminalItem::setCursorBlinkSpeed(const QString &speed)
{
    if (speed == m_cursorBlinkSpeed)
        return;
    m_cursorBlinkSpeed = speed;
    updateCursorBlink();
    emit colorsChanged();
    update();
}

void TerminalItem::setCursorBlinkIntervalMs(int ms)
{
    const int clamped = std::clamp(ms, 150, 2000);
    if (clamped == m_cursorBlinkIntervalMs)
        return;
    m_cursorBlinkIntervalMs = clamped;
    updateCursorBlink();
    emit colorsChanged();
}

void TerminalItem::setCursorStyleForced(bool forced)
{
    if (forced == m_cursorStyleForced)
        return;
    m_cursorStyleForced = forced;
    emit colorsChanged();
    update();
}

void TerminalItem::setCopyOnSelect(bool copy)
{
    if (copy == m_copyOnSelect)
        return;
    m_copyOnSelect = copy;
    emit colorsChanged();
}

void TerminalItem::setSelectionForegroundMode(const QString &mode)
{
    if (mode == m_selectionForegroundMode)
        return;
    m_selectionForegroundMode = mode;
    m_rebuildAll = true;
    emit colorsChanged();
    update();
}

void TerminalItem::setSelectionForeground(const QColor &c)
{
    if (c == m_selectionForeground)
        return;
    m_selectionForeground = c;
    m_rebuildAll = true;
    emit colorsChanged();
    update();
}

void TerminalItem::setSelectionRoundedCorners(bool rounded)
{
    if (rounded == m_selectionRoundedCorners)
        return;
    m_selectionRoundedCorners = rounded;
    m_rebuildAll = true;
    emit colorsChanged();
    update();
}

void TerminalItem::setTerminalAnchor(const QString &anchor)
{
    if (anchor == m_terminalAnchor)
        return;
    m_terminalAnchor = anchor;
    m_rebuildAll = true;
    emit colorsChanged();
    update();
}

void TerminalItem::setAnsiPalette(const QVariantList &list)
{
    if (list == m_paletteList) return;
    m_paletteList = list;
    m_palette.clear();
    for (const QVariant &v : list)
        m_palette.push_back(QColor(v.toString()));
    m_rebuildAll = true;
    emit colorsChanged();
    update();
}

void TerminalItem::setThemeBackground(const QColor &c)
{
    if (c == m_themeBackground) return;
    m_themeBackground = c;
    m_rebuildAll = true;
    emit colorsChanged();
    update();
}

void TerminalItem::setBackground(const QColor &c)
{
    if (c == m_background) return;
    m_background = c;
    m_rebuildAll = true;
    emit colorsChanged();
    update();
}

void TerminalItem::setForeground(const QColor &c)
{
    if (c == m_foreground) return;
    m_foreground = c;
    m_rebuildAll = true;
    emit colorsChanged();
    update();
}

void TerminalItem::setCursorColor(const QColor &c)
{
    if (c == m_cursorColor) return;
    m_cursorColor = c;
    emit colorsChanged();
    update();
}

void TerminalItem::setSelectionColor(const QColor &c)
{
    if (c == m_selectionColor) return;
    m_selectionColor = c;
    m_rebuildAll = true;
    emit colorsChanged();
    update();
}

void TerminalItem::setActive(bool active)
{
    if (active == m_active) return;
    m_active = active;
    updateCursorBlink();
    emit activeChanged();
    update();
}

// Cells snap to device pixels so text and backgrounds line up exactly.
void TerminalItem::updateMetrics()
{
    QFont plain = m_font;
    plain.setLetterSpacing(QFont::AbsoluteSpacing, 0);
    QFontMetricsF fm(plain);
    const qreal dpr = window() ? window()->effectiveDevicePixelRatio() : qApp->devicePixelRatio();
    const qreal advance = fm.horizontalAdvance(QLatin1Char('M'));
    m_cellWidth = std::max(1.0, std::round((advance + m_characterSpacing) * dpr)) / dpr;
    const qreal baseH = fm.ascent() + fm.descent();
    const qreal scaledH = baseH * (1.0 + m_lineHeightPercent / 100.0);
    m_cellHeight = std::max(4.0, std::ceil(scaledH * dpr) / dpr);
    m_ascent = fm.ascent();
    m_font.setLetterSpacing(QFont::AbsoluteSpacing, m_cellWidth - advance);
    m_rebuildAll = true;
    updateGrid();
    // The cells in device pixels may have changed even when the grid
    // didn't (another screen's pixel ratio): Rex hears the sizes again.
    emit gridChanged();
    update();
}

void TerminalItem::updateGrid()
{
    const int cols = qMax(1, int(width() / m_cellWidth));
    const int rows = qMax(1, int(height() / m_cellHeight));
    if (cols != m_columns || rows != m_rows) {
        m_columns = cols;
        m_rows = rows;
        emit gridChanged();
    }
}

void TerminalItem::geometryChange(const QRectF &newGeometry, const QRectF &oldGeometry)
{
    QQuickItem::geometryChange(newGeometry, oldGeometry);
    if (newGeometry.size() != oldGeometry.size()) {
        updateGrid();
        update();
    }
}

void TerminalItem::onOutput()
{
    if (m_core)
        m_core->notified();
    if (m_copy) {
        bool current;
        {
            std::lock_guard lock(m_core->mutex);
            current = m_copy->current(*m_core);
            if (current) m_copy->reveal(m_core->terminal);
        }
        if (!current) leaveCopyMode();
    }
    // Output can move, rewrite or bring a link under the pointer.
    if (m_hovering && m_ctrlHeld)
        updateHoverLink();
    update();
}

void TerminalItem::userInput()
{
    scrollToBottom();
    resetCursorBlink();
}

void TerminalItem::scrollToBottom()
{
    scrollViewport(GHOSTTY_TERMINAL_SCROLL_VIEWPORT_BOTTOM);
}

void TerminalItem::scrollToTop()
{
    scrollViewport(GHOSTTY_TERMINAL_SCROLL_VIEWPORT_TOP);
    emit scrolled();
}

void TerminalItem::scrollToPosition(qreal position)
{
    if (!m_core || m_copy || !std::isfinite(position)) return;
    {
        std::lock_guard lock(m_core->mutex);
        GhosttyTerminalScrollbar bar{};
        if (!m_core->terminal || ghostty_terminal_get(m_core->terminal, GHOSTTY_TERMINAL_DATA_SCROLLBAR, &bar) != GHOSTTY_SUCCESS)
            return;
        GhosttyTerminalScrollViewport v{};
        v.tag = GHOSTTY_TERMINAL_SCROLL_VIEWPORT_ROW;
        v.value.row = std::min(bar.total - bar.len, uint64_t(std::round(std::clamp(position, 0.0, 1.0) * bar.total)));
        ghostty_terminal_scroll_viewport(m_core->terminal, v);
    }
    updateHoverLink();
    update();
    emit scrolled();
}

void TerminalItem::scrollPages(qreal pages)
{
    // Keep a row of context across a page turn.
    scrollLines(pages * std::max(1, m_rows - 1));
}

void TerminalItem::scrollLines(qreal lines)
{
    if (!std::isfinite(lines) || lines == 0) return;
    const int steps = qRound(std::clamp(std::abs(lines), 1.0, double(INT_MAX)));
    scrollViewport(GHOSTTY_TERMINAL_SCROLL_VIEWPORT_DELTA, lines < 0 ? -steps : steps);
    emit scrolled();
}

void TerminalItem::scrollViewport(GhosttyTerminalScrollViewportTag tag, int lines)
{
    if (!m_core) return;
    {
        std::lock_guard lock(m_core->mutex);
        if (m_core->terminal) {
            GhosttyTerminalScrollViewport delta{};
            delta.tag = tag;
            delta.value.delta = lines;
            ghostty_terminal_scroll_viewport(m_core->terminal, delta);
        }
    }
    updateHoverLink();
    update();
}

QString TerminalItem::clipboardText() const
{
    return QGuiApplication::clipboard()->text();
}

QString TerminalItem::primaryText() const
{
    QClipboard *clipboard = QGuiApplication::clipboard();
    return clipboard->supportsSelection() ? clipboard->text(QClipboard::Selection) : QString();
}

void TerminalItem::copyText(const QString &text) const
{
    QGuiApplication::clipboard()->setText(text);
}

bool TerminalItem::bracketedPaste() const
{
    if (!m_core) return false;
    std::lock_guard lock(m_core->mutex);
    GhosttyTerminalModeConfig mode{GHOSTTY_MODE_BRACKETED_PASTE, false};
    return m_core->terminal && ghostty_terminal_get(m_core->terminal, GHOSTTY_TERMINAL_DATA_MODE, &mode) == GHOSTTY_SUCCESS
        && mode.value;
}

int TerminalItem::deviceCellWidth() const
{
    const qreal dpr = window() ? window()->effectiveDevicePixelRatio() : qApp->devicePixelRatio();
    return qRound(m_cellWidth * dpr);
}

int TerminalItem::deviceCellHeight() const
{
    const qreal dpr = window() ? window()->effectiveDevicePixelRatio() : qApp->devicePixelRatio();
    return qRound(m_cellHeight * dpr);
}

bool TerminalItem::hasSelection() const
{
    if (!m_core) return false;
    std::lock_guard lock(m_core->mutex);
    GhosttySelection sel{};
    return m_core->terminal
        && ghostty_terminal_get(m_core->terminal, GHOSTTY_TERMINAL_DATA_SELECTION, &sel) == GHOSTTY_SUCCESS;
}

bool TerminalItem::copySelection()
{
    const QString text = selectedText(m_core.get());
    if (text.isEmpty())
        return false;
    QGuiApplication::clipboard()->setText(text);
    emit copied();
    return true;
}

bool TerminalItem::copyBlockSelection(const QString &blockId) const
{
    const auto core = TerminalCore::find(blockId);
    const QString text = selectedText(core.get());
    if (text.isEmpty())
        return false;
    QGuiApplication::clipboard()->setText(text);
    return true;
}

void TerminalItem::clearSelection()
{
    if (!m_core) return;
    {
        std::lock_guard lock(m_core->mutex);
        GhosttySelection sel{};
        if (!m_core->terminal
            || ghostty_terminal_get(m_core->terminal, GHOSTTY_TERMINAL_DATA_SELECTION, &sel) != GHOSTTY_SUCCESS)
            return;
        ghostty_terminal_set(m_core->terminal, GHOSTTY_TERMINAL_OPT_SELECTION, nullptr);
    }
    update();
}

QSGNode *TerminalItem::updatePaintNode(QSGNode *old, UpdatePaintNodeData *)
{
    auto *root = static_cast<RootNode *>(old);
    if (!root) {
        root = new RootNode;
        root->background = window()->createRectangleNode();
        root->imagesBelow = new QSGTransformNode;
        root->rows = new QSGTransformNode;
        root->imagesAbove = new QSGTransformNode;
        root->links = new QSGTransformNode;
        root->cursor = new QSGTransformNode;
        root->appendChildNode(root->background);
        root->appendChildNode(root->imagesBelow);
        root->appendChildNode(root->rows);
        root->appendChildNode(root->imagesAbove);
        root->appendChildNode(root->links);
        root->appendChildNode(root->cursor);
        m_rebuildAll = true;
    }
    root->background->setRect(boundingRect());

    if (!m_renderState) {
        ghostty_render_state_new(nullptr, &m_renderState);
        ghostty_render_state_row_iterator_new(nullptr, &m_rowIterator);
        ghostty_render_state_row_cells_new(nullptr, &m_rowCells);
    }

    bool haveTerminal = false;
    GhosttyTerminalScrollbar bar{};
    GhosttyPointCoordinate copyCursor{};
    bool copyVisible = false;
    bool haveStreamBg = false;
    bool hasBg = true, hasFg = true, reverse = false;
    QColor streamBg, streamFg, effectiveBg, effectiveFg;
    bool haveStreamFg = false;
    GhosttyColorRgb defaultPalette[256];
    bool haveDefaultPalette = false;
    if (m_core) {
        std::lock_guard lock(m_core->mutex);
        if (m_core->terminal) {
            const auto result = ghostty_render_state_update(m_renderState, m_core->terminal);
            ghostty_terminal_get(m_core->terminal, GHOSTTY_TERMINAL_DATA_SCROLLBAR, &bar);
            m_renderedSerial = result == GHOSTTY_SUCCESS ? m_core->terminalSerial : 0;
            copyVisible = m_copy && m_copy->current(*m_core)
                && ghostty_tracked_grid_ref_point(m_copy->cursor, GHOSTTY_POINT_TAG_VIEWPORT, &copyCursor) == GHOSTTY_SUCCESS;
            root->images.collect(m_renderState, m_core->terminal);
            haveTerminal = true;
            // The default background, ignoring a program's OSC 11 override.
            GhosttyColorRgb rgb;
            if (ghostty_terminal_get(m_core->terminal, GHOSTTY_TERMINAL_DATA_COLOR_BACKGROUND_DEFAULT, &rgb)
                == GHOSTTY_SUCCESS) {
                streamBg = toQColor(rgb);
                haveStreamBg = true;
            }
            haveDefaultPalette = ghostty_terminal_get(m_core->terminal, GHOSTTY_TERMINAL_DATA_COLOR_PALETTE_DEFAULT,
                                                      defaultPalette) == GHOSTTY_SUCCESS;
            if (ghostty_terminal_get(m_core->terminal, GHOSTTY_TERMINAL_DATA_COLOR_FOREGROUND_DEFAULT, &rgb)
                == GHOSTTY_SUCCESS) {
                streamFg = toQColor(rgb);
                haveStreamFg = true;
            }
            // A fresh block's first snapshot can arrive before its theme, with
            // no colors at all. Until it has some (a theme or a program's own
            // OSC 10/11), draw it in the card's colors, not libghostty's black.
            hasBg = ghostty_terminal_get(m_core->terminal, GHOSTTY_TERMINAL_DATA_COLOR_BACKGROUND, &rgb)
                == GHOSTTY_SUCCESS;
            if (hasBg)
                effectiveBg = toQColor(rgb);
            hasFg = ghostty_terminal_get(m_core->terminal, GHOSTTY_TERMINAL_DATA_COLOR_FOREGROUND, &rgb)
                == GHOSTTY_SUCCESS;
            if (hasFg)
                effectiveFg = toQColor(rgb);
            GhosttyTerminalModeConfig query{GHOSTTY_MODE_REVERSE_COLORS, false};
            reverse = ghostty_terminal_get(m_core->terminal, GHOSTTY_TERMINAL_DATA_MODE, &query) == GHOSTTY_SUCCESS
                && query.value;
            GhosttyTerminalScreen screen = GHOSTTY_TERMINAL_SCREEN_PRIMARY;
            const bool altScreen =
                ghostty_terminal_get(m_core->terminal, GHOSTTY_TERMINAL_DATA_ACTIVE_SCREEN, &screen) == GHOSTTY_SUCCESS
                && screen == GHOSTTY_TERMINAL_SCREEN_ALTERNATE;
            if (altScreen != m_alternateScreen) {
                m_alternateScreen = altScreen;
                QMetaObject::invokeMethod(this, [this] { emit alternateScreenChanged(); }, Qt::QueuedConnection);
            }
        }
    }
    const qreal scrollSize = bar.total ? qreal(bar.len) / bar.total : 1.0;
    const qreal scrollPosition = bar.total ? qreal(bar.offset) / bar.total : 0.0;
    if (m_scrollSize != scrollSize || m_scrollPosition != scrollPosition) {
        m_scrollSize = scrollSize;
        m_scrollPosition = scrollPosition;
        QMetaObject::invokeMethod(this, [this] { emit scrollbarChanged(); }, Qt::QueuedConnection);
    }
    if (!haveTerminal) {
        root->background->setColor(m_background);
        root->cursorTarget.reset();
        root->images.clear(root->imagesBelow, root->imagesAbove);
        deleteChildren(root->rows);
        deleteChildren(root->links);
        deleteChildren(root->cursor);
        root->rowNodes.clear();
        root->segments.clear();
        root->cellSegment.clear();
        root->cellColumns.clear();
        root->cellBg.clear();
        root->cellFg.clear();
        return root;
    }

    GhosttyRenderStateColors colors = GHOSTTY_INIT_SIZED(GhosttyRenderStateColors);
    ghostty_render_state_get(m_renderState, GHOSTTY_RENDER_STATE_DATA_COLORS, &colors);
    // In reverse video libghostty hands back the pair already swapped.
    // Resolve the pair the right way round, then swap it back at the end,
    // so reverse video still uses our card and text colors.
    const bool swapped = reverse && hasBg && hasFg;
    QColor defaultBg = toQColor(swapped ? colors.foreground : colors.background);
    // Draw the card's color in place of the theme's background while the
    // program leaves the background alone. Compare against the default the
    // stream itself carries, which is the theme it was rendered with: right
    // after a theme change the stream can still hold the old one, and
    // `themeBackground` already names the new one.
    const bool streamDefault = haveStreamBg && defaultBg.rgb() == streamBg.rgb();
    const bool themeDefault = m_themeBackground.isValid() && defaultBg.rgb() == m_themeBackground.rgb();
    QColor defaultFg = toQColor(swapped ? colors.background : colors.foreground);
    const bool onOurCard = streamDefault || themeDefault;
    // An ANSI color (0-15) the program hasn't redefined, in our palette when
    // we draw on our own card; otherwise what the stream resolved.
    const auto ansi = [&](const GhosttyStyleColor &c, const QColor &resolved) {
        if (!onOurCard || c.tag != GHOSTTY_STYLE_COLOR_PALETTE || !haveDefaultPalette)
            return resolved;
        const int i = c.value.palette;
        if (i >= 16 || i >= int(m_palette.size()) || !m_palette[size_t(i)].isValid())
            return resolved;
        const GhosttyColorRgb cur = colors.palette[i], def = defaultPalette[i];
        if (cur.r != def.r || cur.g != def.g || cur.b != def.b)
            return resolved;
        return m_palette[size_t(i)];
    };
    if (streamDefault || themeDefault) {
        defaultBg = m_background;
        // The stream's colors are its owner's theme, which may be another
        // client's. Our card goes with our text color, unless the program
        // set its own.
        if (!haveStreamFg || defaultFg.rgb() == streamFg.rgb())
            defaultFg = m_foreground;
    }
    if (swapped)
        std::swap(defaultBg, defaultFg);
    if (!hasBg || !hasFg) {
        // The render state falls back to white on black for whichever color
        // is missing, so build the pair from what the terminal has and the
        // card's colors for the rest, then honor reverse video.
        QColor bg = hasBg && !(haveStreamBg && effectiveBg.rgb() == streamBg.rgb()) ? effectiveBg : m_background;
        QColor fg = hasFg ? effectiveFg : m_foreground;
        if (reverse)
            std::swap(bg, fg);
        defaultBg = bg;
        defaultFg = fg;
    }
    root->background->setColor(defaultBg);
    // Selected cells: the selection color, made opaque on the background so
    // text can be checked against what's actually drawn.
    QColor selectionBg = m_selectionColor.isValid() ? m_selectionColor : QColor(0x2b, 0x3a, 0x55);
    if (selectionBg.alphaF() < 1.0) {
        const qreal a = selectionBg.alphaF();
        selectionBg = QColor::fromRgbF(selectionBg.redF() * a + defaultBg.redF() * (1 - a),
                                       selectionBg.greenF() * a + defaultBg.greenF() * (1 - a),
                                       selectionBg.blueF() * a + defaultBg.blueF() * (1 - a));
    }

    GhosttyRenderStateDirty dirty = GHOSTTY_RENDER_STATE_DIRTY_FULL;
    ghostty_render_state_get(m_renderState, GHOSTTY_RENDER_STATE_DATA_DIRTY, &dirty);
    uint16_t termRows = 0;
    ghostty_render_state_get(m_renderState, GHOSTTY_RENDER_STATE_DATA_ROWS, &termRows);
    m_anchorOffset = (m_terminalAnchor == QLatin1String("bottom"))
        ? std::max<qreal>(0.0, height() - termRows * m_cellHeight)
        : 0.0;
    QMatrix4x4 anchorMatrix;
    if (m_anchorOffset > 0.0)
        anchorMatrix.translate(0.0f, float(m_anchorOffset));
    root->imagesBelow->setMatrix(anchorMatrix);
    root->rows->setMatrix(anchorMatrix);
    root->imagesAbove->setMatrix(anchorMatrix);
    root->links->setMatrix(anchorMatrix);
    root->cursor->setMatrix(anchorMatrix);
    const bool full = m_rebuildAll || dirty == GHOSTTY_RENDER_STATE_DIRTY_FULL
        || root->rowNodes.size() != termRows;
    if (root->rowNodes.size() != termRows) {
        deleteChildren(root->rows);
        root->rowNodes.assign(termRows, nullptr);
        root->segments.assign(termRows, {});
        root->cellSegment.assign(termRows, {});
        root->cellColumns.assign(termRows, {});
        root->cellBg.assign(termRows, {});
        root->cellFg.assign(termRows, {});
        for (auto &node : root->rowNodes) {
            node = new QSGTransformNode;
            root->rows->appendChildNode(node);
        }
    }

    const qreal textTop = (m_cellHeight - (QFontMetricsF(m_font).ascent() + QFontMetricsF(m_font).descent())) / 2;
    QFontMetricsF primaryMetrics(m_font);
    const QFontMetricsF decoMetrics(m_font);
    const qreal lineW = std::max<qreal>(1.0, decoMetrics.lineWidth());
    // Draws a segment of the row at `top` into `parent`: its underline, then
    // its text, struck through when styled so. Everything is in `color` when
    // it's valid, as under a block cursor, else in the segment's own colors.
    // Underlines are drawn here rather than by the font, so every SGR 4
    // style (single, double, curly, dotted, dashed) and SGR 58 color shows,
    // on text and blank cells alike.
    const auto drawSegment = [&](QSGNode *parent, qreal top, const Segment &seg, const QColor &color) {
        const CellStyle &st = seg.style;
        const QColor fg = color.isValid() ? color : st.fg;
        const qreal x = seg.start * m_cellWidth, w = seg.span * m_cellWidth;
        const qreal baseline = top + textTop + decoMetrics.ascent();
        auto rect = [&](qreal rx, qreal ry, qreal rw, qreal rh, const QColor &c) {
            if (rw <= 0)
                return;
            auto *node = window()->createRectangleNode();
            node->setRect(QRectF(rx, ry, rw, rh));
            node->setColor(c);
            parent->appendChildNode(node);
        };
        if (st.underline > GHOSTTY_SGR_UNDERLINE_NONE) {
            const QColor uc = color.isValid() ? color : st.underlineColor.isValid() ? st.underlineColor : st.fg;
            const qreal uy = baseline + decoMetrics.underlinePos();
            switch (st.underline) {
            case GHOSTTY_SGR_UNDERLINE_DOUBLE:
                rect(x, uy - lineW, w, lineW, uc);
                rect(x, uy + lineW, w, lineW, uc);
                break;
            case GHOSTTY_SGR_UNDERLINE_CURLY: {
                // A small square wave, about four steps per cell.
                const qreal step = std::max<qreal>(2.0, m_cellWidth / 4.0);
                int k = 0;
                for (qreal xx = x; xx < x + w; xx += step, ++k)
                    rect(xx, uy + ((k & 1) ? lineW : -lineW), std::min(step, x + w - xx), lineW, uc);
                break;
            }
            case GHOSTTY_SGR_UNDERLINE_DOTTED:
                for (qreal xx = x; xx < x + w; xx += 2 * lineW + 1)
                    rect(xx, uy, std::min(lineW + 0.5, x + w - xx), lineW, uc);
                break;
            case GHOSTTY_SGR_UNDERLINE_DASHED: {
                const qreal dash = std::max<qreal>(3.0, m_cellWidth * 0.6), gap = std::max<qreal>(2.0, m_cellWidth * 0.4);
                for (qreal xx = x; xx < x + w; xx += dash + gap)
                    rect(xx, uy, std::min(dash, x + w - xx), lineW, uc);
                break;
            }
            default:
                rect(x, uy, w, lineW, uc);
            }
        }
        if (seg.text.isEmpty()) {
            if (st.strike)
                rect(x, baseline - decoMetrics.strikeOutPos(), w, lineW, fg);
            return;
        }
        QFont font = m_font;
        const bool allowBold = m_boldItalic == QLatin1String("both") || m_boldItalic == QLatin1String("bold");
        const bool allowItalic = m_boldItalic == QLatin1String("both") || m_boldItalic == QLatin1String("italic");
        const bool bold = allowBold && st.bold;
        const bool italic = allowItalic && st.italic;
        if (bold || italic) {
            // A named regular style overrides QFont's weight and slant.
            // An empty face lets Qt select the appropriate variant instead.
            font.setStyleName(bold && italic ? m_boldItalicFace : bold ? m_boldFace : m_italicFace);
            if (bold) font.setBold(true);
            if (italic) font.setItalic(true);
        }
        font.setStrikeOut(st.strike);
        QTextLayout layout(seg.text, font);
        layout.setCacheEnabled(true);
        layout.beginLayout();
        QTextLine line = layout.createLine();
        line.setPosition(QPointF(0, 0));
        layout.endLayout();
        auto *text = window()->createTextNode();
        text->setRenderType(QSGTextNode::NativeRendering);
        text->setColor(fg);
        text->addTextLayout(QPointF(x, top + textTop), &layout);
        parent->appendChildNode(text);
    };

    ghostty_render_state_get(m_renderState, GHOSTTY_RENDER_STATE_DATA_ROW_ITERATOR, &m_rowIterator);
    int y = 0;
    while (ghostty_render_state_row_iterator_next(m_rowIterator) && y < int(termRows)) {
        bool rowDirty = false;
        ghostty_render_state_row_get(m_rowIterator, GHOSTTY_RENDER_STATE_ROW_DATA_DIRTY, &rowDirty);
        if (!full && !rowDirty) {
            ++y;
            continue;
        }

        QSGTransformNode *rowNode = root->rowNodes[size_t(y)];
        deleteChildren(rowNode);
        auto &segments = root->segments[size_t(y)];
        segments.clear();
        const qreal top = y * m_cellHeight;

        ghostty_render_state_row_get(m_rowIterator, GHOSTTY_RENDER_STATE_ROW_DATA_CELLS, &m_rowCells);
        // The row's selected columns. A selection change marks the whole
        // screen dirty, so rows are rebuilt whenever this moves.
        GhosttyRenderStateRowSelection rowSel = GHOSTTY_INIT_SIZED(GhosttyRenderStateRowSelection);
        const bool rowSelected = ghostty_render_state_row_get(m_rowIterator, GHOSTTY_RENDER_STATE_ROW_DATA_SELECTION,
                                                              &rowSel) == GHOSTTY_SUCCESS;

        // Collect the row's cells first, then emit merged runs.
        struct Cell { QString text; QColor bg; bool hasBg; bool selected; CellStyle style; int width; };
        std::vector<Cell> cells;
        uint32_t cps[16];
        while (ghostty_render_state_row_cells_next(m_rowCells)) {
            CellStyle plain;
            plain.fg = defaultFg;
            Cell cell{QString(), defaultBg, false, false, plain, 1};
            GhosttyCell raw = 0;
            ghostty_render_state_row_cells_get(m_rowCells, GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_RAW, &raw);
            GhosttyCellWide wide = GHOSTTY_CELL_WIDE_NARROW;
            ghostty_cell_get(raw, GHOSTTY_CELL_DATA_WIDE, &wide);
            if (wide == GHOSTTY_CELL_WIDE_SPACER_TAIL || wide == GHOSTTY_CELL_WIDE_SPACER_HEAD) {
                cell.width = 0;
            } else if (wide == GHOSTTY_CELL_WIDE_WIDE) {
                cell.width = 2;
            }

            // Up to 16 codepoints per cell (base plus combining marks); a
            // longer cluster keeps its first 16.
            GhosttyCodepointBuffer graphemes{cps, 16, 0};
            const GhosttyResult got = ghostty_render_state_row_cells_get(
                m_rowCells, GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_GRAPHEMES_BUF, &graphemes);
            // Kitty's image placeholder (U+10EEEE) marks where an image
            // goes; the image is drawn there, not the character.
            if ((got == GHOSTTY_SUCCESS || got == GHOSTTY_OUT_OF_SPACE) && graphemes.len > 0 && cps[0] != 0x10EEEE)
                cell.text = QString::fromUcs4(reinterpret_cast<const char32_t *>(cps),
                                              static_cast<qsizetype>(std::min<size_t>(graphemes.len, 16)));

            GhosttyColorRgb rgb;
            QColor fg = defaultFg;
            if (ghostty_render_state_row_cells_get(m_rowCells, GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_FG_COLOR, &rgb) == GHOSTTY_SUCCESS)
                fg = toQColor(rgb);
            if (ghostty_render_state_row_cells_get(m_rowCells, GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_BG_COLOR, &rgb) == GHOSTTY_SUCCESS) {
                cell.bg = toQColor(rgb);
                cell.hasBg = true;
                // A cleared cell (EL/ED with a palette background) keeps its
                // index in the raw cell, not in a style.
                GhosttyCellContentTag tag = GHOSTTY_CELL_CONTENT_CODEPOINT;
                GhosttyColorPaletteIndex index = 0;
                if (ghostty_cell_get(raw, GHOSTTY_CELL_DATA_CONTENT_TAG, &tag) == GHOSTTY_SUCCESS
                    && tag == GHOSTTY_CELL_CONTENT_BG_COLOR_PALETTE
                    && ghostty_cell_get(raw, GHOSTTY_CELL_DATA_COLOR_PALETTE, &index) == GHOSTTY_SUCCESS) {
                    GhosttyStyleColor c{};
                    c.tag = GHOSTTY_STYLE_COLOR_PALETTE;
                    c.value.palette = index;
                    cell.bg = ansi(c, cell.bg);
                }
            }

            bool styled = false;
            ghostty_render_state_row_cells_get(m_rowCells, GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_HAS_STYLING, &styled);
            if (styled) {
                GhosttyStyle style{};
                ghostty_render_state_row_cells_get(m_rowCells, GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_STYLE, &style);
                cell.style.bold = (style.flags & GHOSTTY_STYLE_FLAG_BOLD) != 0;
                cell.style.italic = (style.flags & GHOSTTY_STYLE_FLAG_ITALIC) != 0;
                cell.style.underline = GHOSTTY_STYLE_UNDERLINE(style);
                if (style.underline_color.tag == GHOSTTY_STYLE_COLOR_RGB)
                    cell.style.underlineColor = toQColor(style.underline_color.value.rgb);
                else if (style.underline_color.tag == GHOSTTY_STYLE_COLOR_PALETTE)
                    cell.style.underlineColor = ansi(style.underline_color,
                                                     toQColor(colors.palette[style.underline_color.value.palette]));
                if (m_boldBright && cell.style.bold && style.fg_color.tag == GHOSTTY_STYLE_COLOR_PALETTE
                    && style.fg_color.value.palette < 8) {
                    style.fg_color.value.palette += 8;
                    fg = toQColor(colors.palette[style.fg_color.value.palette]);
                }
                fg = ansi(style.fg_color, fg);
                if (cell.hasBg)
                    cell.bg = ansi(style.bg_color, cell.bg);
                cell.style.strike = ((style.flags & GHOSTTY_STYLE_FLAG_STRIKETHROUGH) != 0);
                if (style.flags & GHOSTTY_STYLE_FLAG_INVERSE) {
                    const QColor bg = cell.bg;
                    cell.bg = fg;
                    cell.hasBg = true;
                    fg = bg;
                }
                if (style.flags & GHOSTTY_STYLE_FLAG_FAINT)
                    fg.setAlphaF(0.55);
                if (style.flags & GHOSTTY_STYLE_FLAG_INVISIBLE) {
                    // Concealed: draw nothing, and keep it out of the text the
                    // block cursor redraws on top.
                    fg = cell.bg;
                    cell.text.clear();
                    cell.style.underline = 0;
                    cell.style.strike = false;
                }
            }
            const bool isInvisible = styled && cell.text.isEmpty() && fg == cell.bg;
            // Drawing glyphs can use their foreground as a continuation of
            // an adjacent cell's background, as in OpenCode's prompt border.
            const bool adjustTextColor = !isInvisible && (cell.text.isEmpty() || !isGraphicsElement(cps[0]));
            if (adjustTextColor && m_forceThemePalette && !m_palette.empty() && fg.rgb() != defaultFg.rgb()) {
                // Snap arbitrary RGB/256 text colors to the nearest theme ANSI color.
                int bestDist = INT_MAX;
                QColor best = fg;
                for (const QColor &p : m_palette) {
                    if (!p.isValid())
                        continue;
                    const int dr = fg.red() - p.red();
                    const int dg = fg.green() - p.green();
                    const int db = fg.blue() - p.blue();
                    const int d = dr * dr + dg * dg + db * db;
                    if (d < bestDist) {
                        bestDist = d;
                        best = p;
                    }
                }
                best.setAlphaF(fg.alphaF());
                fg = best;
            }
            if (adjustTextColor && (m_improveTextContrast || m_forceThemePalette)) {
                const QColor effBg = cell.hasBg ? cell.bg : defaultBg;
                QColor opaqueFg = fg;
                opaqueFg.setAlphaF(1.0);
                if (contrast(opaqueFg, effBg) < 3.0) {
                    QColor fixed = readableOn(opaqueFg, effBg, defaultFg);
                    fixed.setAlphaF(fg.alphaF());
                    fg = fixed;
                }
            }
            if (const int col = int(cells.size()); rowSelected && col >= rowSel.start_x && col <= rowSel.end_x) {
                cell.selected = true;
                // Explicit or the default (which a program can set with
                // OSC 11), whichever the cell is drawn on.
                if ((cell.hasBg ? cell.bg : defaultBg).rgb() == selectionBg.rgb()) {
                    // The cell is already the selection's color: swap its
                    // colors instead, so the selection still shows.
                    // (Text drawn in its own background, like concealed
                    // text, takes the theme's text color as the fill.)
                    const QColor bg = cell.hasBg ? cell.bg : defaultBg;
                    QColor fill(fg.rgb());
                    if (fill == QColor(bg.rgb())) fill = QColor(defaultFg.rgb());
                    if (fill == QColor(bg.rgb())) fill = bg.lightness() > 127 ? QColor(Qt::black) : QColor(Qt::white);
                    cell.bg = fill;
                    cell.hasBg = true;
                    fg = bg;
                } else {
                    cell.bg = selectionBg;
                    cell.hasBg = true;
                    if (m_selectionForegroundMode == QLatin1String("invert"))
                        fg = readableOn(defaultBg, selectionBg, defaultFg);
                    else if (m_selectionForegroundMode == QLatin1String("theme") && m_selectionForeground.isValid())
                        fg = readableOn(m_selectionForeground, selectionBg, defaultFg);
                    else
                        fg = readableOn(fg, selectionBg, defaultFg);
                }
            }
            cell.style.fg = fg;
            cells.push_back(std::move(cell));
        }

        // Backgrounds: merge neighbouring cells with the same explicit color.
        int col = 0;
        for (size_t i = 0; i < cells.size();) {
            const Cell &c = cells[i];
            if (!c.hasBg || c.bg == defaultBg) {
                col += 1;
                ++i;
                continue;
            }
            const int start = col;
            size_t j = i;
            while (j < cells.size() && cells[j].hasBg && cells[j].bg == c.bg && cells[j].selected == c.selected) {
                ++col;
                ++j;
            }
            const QRectF bgRect(start * m_cellWidth, top, (col - start) * m_cellWidth, m_cellHeight);
            if (c.selected && m_selectionRoundedCorners && bgRect.width() >= 4.0 && bgRect.height() >= 4.0) {
                addRoundedRectNode(rowNode, bgRect, std::min<qreal>(4.0, m_cellHeight * 0.25), c.bg);
            } else {
                auto *rect = window()->createRectangleNode();
                rect->setRect(bgRect);
                rect->setColor(c.bg);
                rowNode->appendChildNode(rect);
            }
            i = j;
        }

        // Text: one layout per segment of same-style cells in the primary
        // font. Wide cells and fallback glyphs get their own segment so the
        // grid never drifts.
        auto &bgs = root->cellBg[size_t(y)];
        auto &fgs = root->cellFg[size_t(y)];
        auto &widths = root->cellColumns[size_t(y)];
        auto &cellSegment = root->cellSegment[size_t(y)];
        bgs.resize(cells.size());
        fgs.resize(cells.size());
        widths.resize(cells.size());
        cellSegment.assign(cells.size(), -1);
        for (size_t c = 0; c < cells.size(); ++c) {
            bgs[c] = cells[c].bg;
            fgs[c] = cells[c].style.fg;
            widths[c] = cells[c].width;
        }
        const auto addSegment = [&](Segment seg) {
            const int index = int(segments.size());
            for (int c = seg.start; c < seg.start + seg.span && c < int(cells.size()); ++c)
                cellSegment[size_t(c)] = index;
            drawSegment(rowNode, top, seg, QColor());
            segments.push_back(std::move(seg));
        };
        size_t i = 0;
        while (i < cells.size()) {
            // Underline and strike on blank cells a run doesn't start with
            // (such as leading spaces) are drawn as lines, since there's no
            // text to carry them.
            if (cells[i].text.isEmpty() || cells[i].text == u" " || cells[i].width == 0) {
                const CellStyle &st = cells[i].style;
                if (cells[i].width > 0 && (st.underline || st.strike))
                    addSegment({int(i), cells[i].width, QString(), st});
                ++i;
                continue;
            }
            // The grid is in VT order and, as in Ghostty, drawn that way,
            // with no bidi. Qt's layout reorders right-to-left text, and an
            // embedding or override control reorders everything after it,
            // so a cell holding either is laid out on its own at its own
            // column: each Hebrew or Arabic letter draws in the cell it
            // copies from, shaped with its own marks.
            const auto reorders = [](const QString &text) {
                for (const char32_t cp : text.toUcs4()) {
                    switch (QChar::direction(cp)) {
                    case QChar::DirR:
                    case QChar::DirAL:
                    case QChar::DirLRE:
                    case QChar::DirLRO:
                    case QChar::DirRLE:
                    case QChar::DirRLO:
                    case QChar::DirPDF:
                    case QChar::DirLRI:
                    case QChar::DirRLI:
                    case QChar::DirFSI:
                    case QChar::DirPDI:
                        return true;
                    default:
                        break;
                    }
                }
                return false;
            };
            const auto fitsGrid = [&](const Cell &c) {
                return c.width == 1 && !c.text.isEmpty()
                    && primaryMetrics.inFontUcs4(c.text.toUcs4().value(0)) && !reorders(c.text);
            };
            const size_t start = i;
            Segment seg{int(start), std::max(cells[i].width, 1), cells[i].text, cells[i].style};
            ++i;
            if (fitsGrid(cells[start])) {
                while (i < cells.size() && cells[i].width != 0 && fitsGrid(cells[i])
                       && cells[i].style == seg.style) {
                    seg.text += cells[i].text;
                    seg.span += 1;
                    ++i;
                }
            }
            addSegment(std::move(seg));
        }
        ++y;
    }
    ghostty_render_state_clean(m_renderState);
    if (m_rebuildAll) root->cursorTarget.reset();
    m_rebuildAll = false;
    root->images.draw(window(), root->imagesBelow, root->imagesAbove, m_cellWidth, m_cellHeight,
                      window()->effectiveDevicePixelRatio(), boundingRect());

    // The link under the pointer while Ctrl is held, underlined in its own
    // text color.
    deleteChildren(root->links);
    if (!m_linkSpans.empty()) {
        const QFontMetricsF fm(m_font);
        const qreal lineW = std::max<qreal>(1.0, fm.lineWidth());
        for (const LinkSpan &span : m_linkSpans) {
            if (span.row < 0 || span.row >= int(termRows))
                continue;
            const auto &fgs = root->cellFg[size_t(span.row)];
            QColor color = size_t(span.first) < fgs.size() && fgs[size_t(span.first)].isValid()
                ? fgs[size_t(span.first)] : defaultFg;
            color.setAlphaF(1.0);
            auto *rect = window()->createRectangleNode();
            rect->setRect(QRectF(span.first * m_cellWidth,
                                 span.row * m_cellHeight + textTop + fm.ascent() + fm.underlinePos(),
                                 (span.last - span.first + 1) * m_cellWidth, lineW));
            rect->setColor(color);
            root->links->appendChildNode(rect);
        }
    }

    // Cursor.
    deleteChildren(root->cursor);
    bool inViewport = false, visible = false, blinking = false;
    ghostty_render_state_get(m_renderState, GHOSTTY_RENDER_STATE_DATA_CURSOR_VIEWPORT_HAS_VALUE, &inViewport);
    ghostty_render_state_get(m_renderState, GHOSTTY_RENDER_STATE_DATA_CURSOR_VISIBLE, &visible);
    ghostty_render_state_get(m_renderState, GHOSTTY_RENDER_STATE_DATA_CURSOR_BLINKING, &blinking);
    if (copyVisible) {
        inViewport = visible = true;
        blinking = false;
    }
    if (blinking != m_cursorBlinking) {
        // The GUI thread waits while this runs, so the timer starts after.
        m_cursorBlinking = blinking;
        QMetaObject::invokeMethod(this, [this] { updateCursorBlink(); }, Qt::QueuedConnection);
    }
    uint16_t cx = 0, cy = 0;
    bool wideTail = false;
    if (inViewport) {
        ghostty_render_state_get(m_renderState, GHOSTTY_RENDER_STATE_DATA_CURSOR_VIEWPORT_X, &cx);
        ghostty_render_state_get(m_renderState, GHOSTTY_RENDER_STATE_DATA_CURSOR_VIEWPORT_Y, &cy);
        ghostty_render_state_get(m_renderState, GHOSTTY_RENDER_STATE_DATA_CURSOR_VIEWPORT_WIDE_TAIL, &wideTail);
        if (copyVisible) {
            cx = copyCursor.x;
            cy = uint16_t(copyCursor.y);
            wideTail = false;
        }
        m_cursorPos = QPointF(cx * m_cellWidth, cy * m_cellHeight);
    }
    const bool focused = hasActiveFocus() && m_active;
    // Keep the IME cursor and hit testing at the real position. Only the
    // shape and its clipped glyph glide, and never across an invisible gap.
    const bool glide = m_cursorSmooth && focused && visible && inViewport && m_preedit.isEmpty();
    if (!glide)
        root->cursorTarget.reset();
    // A focused blinking cursor is gone for the hidden half of its blink.
    if (inViewport && visible && !(focused && m_cursorBlinking && !m_blinkShown)) {
        // On a wide character the cursor covers both its cells, as in
        // Ghostty: from the character's own cell, even when the cursor
        // sits on the spacer after it.
        const uint16_t col = wideTail && cx > 0 ? uint16_t(cx - 1) : cx;
        const auto &widths = root->cellColumns.size() > cy ? root->cellColumns[cy] : std::vector<int>{};
        const int span = (wideTail && cx > 0) || (col < widths.size() && widths[col] == 2) ? 2 : 1;
        GhosttyCursorStyle cstyle = GHOSTTY_CURSOR_STYLE_BLOCK;
        ghostty_render_state_get(m_renderState, GHOSTTY_RENDER_STATE_DATA_CURSOR_VISUAL_STYLE, &cstyle);
        auto preferredCursorStyle = [&]() {
            if (m_cursorStyle == QLatin1String("bar"))
                return GHOSTTY_CURSOR_STYLE_BAR;
            if (m_cursorStyle == QLatin1String("underline"))
                return GHOSTTY_CURSOR_STYLE_UNDERLINE;
            return GHOSTTY_CURSOR_STYLE_BLOCK;
        };
        if (m_cursorStyleForced || cstyle == GHOSTTY_CURSOR_STYLE_BLOCK)
            cstyle = preferredCursorStyle();
        QColor cursorColor = colors.cursor_has_value ? toQColor(colors.cursor) : m_cursorColor;
        // Reverse video or a program's colors can put the cell under the
        // cursor on, or near, the cursor's own color. Below 3:1 against the
        // cell, use the cell's text color, or black or white, whichever
        // stands out.
        const auto at = [&](const std::vector<std::vector<QColor>> &grid, const QColor &fallback) {
            return cy < grid.size() && col < grid[cy].size() && grid[cy][col].isValid() ? grid[cy][col] : fallback;
        };
        const QColor cellBg = at(root->cellBg, defaultBg);
        QColor cellFg = at(root->cellFg, defaultFg);
        cellFg.setAlphaF(1.0);
        if (contrast(cursorColor, cellBg) < 3.0) {
            const QColor bw = contrast(Qt::black, cellBg) > contrast(Qt::white, cellBg) ? QColor(Qt::black) : QColor(Qt::white);
            cursorColor = contrast(cellFg, cellBg) >= 3.0 ? cellFg : bw;
        }
        const QRectF cell(col * m_cellWidth, cy * m_cellHeight, span * m_cellWidth, m_cellHeight);
        if (glide) {
            using Clock = std::chrono::steady_clock;
            const auto now = Clock::now();
            if (root->cursorTarget != cell.topLeft()) {
                root->cursorStart = root->cursorTarget ? root->cursorDrawn : cell.topLeft();
                root->cursorTarget = cell.topLeft();
                root->cursorMoved = now;
            }
            const qreal t = std::min(1.0, std::chrono::duration<double>(now - root->cursorMoved).count() / 0.075);
            const QPointF shift = (root->cursorStart - cell.topLeft()) * ((1 - t) * (1 - t));
            root->cursorDrawn = cell.topLeft() + shift;
            if (!shift.isNull()) {
                QMatrix4x4 transform = anchorMatrix;
                transform.translate(float(shift.x()), float(shift.y()));
                root->cursor->setMatrix(transform);
                QMetaObject::invokeMethod(this, &TerminalItem::update, Qt::QueuedConnection);
            }
        }

        auto addRect = [&](const QRectF &r) {
            if (m_cursorRounded && window()->rendererInterface()->graphicsApi() != QSGRendererInterface::Software) {
                addRoundedRectNode(root->cursor, r, 2.0, cursorColor);
                return;
            }
            auto *node = window()->createRectangleNode();
            node->setRect(r);
            node->setColor(cursorColor);
            root->cursor->appendChildNode(node);
        };
        const qreal t = std::min({std::clamp(m_cursorThickness, 0.5, 3.0), cell.width(), cell.height()});
        if (!focused || cstyle == GHOSTTY_CURSOR_STYLE_BLOCK_HOLLOW) {
            addRect({cell.left(), cell.top(), cell.width(), t});
            addRect({cell.left(), cell.bottom() - t, cell.width(), t});
            addRect({cell.left(), cell.top(), t, cell.height()});
            addRect({cell.right() - t, cell.top(), t, cell.height()});
        } else if (cstyle == GHOSTTY_CURSOR_STYLE_BAR) {
            addRect({cell.left(), cell.top(), t, cell.height()});
        } else if (cstyle == GHOSTTY_CURSOR_STYLE_UNDERLINE) {
            addRect({cell.left(), cell.bottom() - t, cell.width(), t});
        } else {
            addRect(cell);
            // Redraw what the row drew under a block cursor, all of a wide
            // character: the segment's own layout, so the glyph keeps its
            // weight, slant and shaping, with its underline and strike. As in
            // Ghostty, all of it takes the cursor's text color, the cell's
            // background (already swapped for inverse video), clipped to the
            // cursor so the rest of the run stays as drawn.
            const Segment *seg = nullptr;
            if (cy < root->cellSegment.size() && col < root->cellSegment[cy].size())
                if (const int index = root->cellSegment[cy][col]; index >= 0)
                    seg = &root->segments[cy][size_t(index)];
            if (seg) {
                auto *clip = new QSGClipNode;
                auto *geometry = new QSGGeometry(QSGGeometry::defaultAttributes_Point2D(), 4);
                QSGGeometry::updateRectGeometry(geometry, cell);
                clip->setGeometry(geometry);
                clip->setFlag(QSGNode::OwnsGeometry);
                clip->setIsRectangular(true);
                clip->setClipRect(cell);
                drawSegment(clip, cell.top(), *seg, cellBg);
                root->cursor->appendChildNode(clip);
            }
        }
    }

    // The input method's preedit goes where the cursor is, even when the
    // program has hidden the cursor (CSI ? 25 l) to draw its own.
    if (inViewport && !m_preedit.isEmpty()) {
        QFont font = m_font;
        font.setUnderline(true);
        QTextLayout layout(m_preedit, font);
        layout.beginLayout();
        layout.createLine().setPosition(QPointF(0, 0));
        layout.endLayout();
        const qreal x = preeditX();
        auto *bg = window()->createRectangleNode();
        bg->setRect(QRectF(x, m_cursorPos.y(), layout.boundingRect().width(), m_cellHeight));
        bg->setColor(defaultBg);
        root->cursor->appendChildNode(bg);
        auto *text = window()->createTextNode();
        text->setRenderType(QSGTextNode::NativeRendering);
        text->setColor(defaultFg);
        text->addTextLayout(QPointF(x, m_cursorPos.y() + textTop), &layout);
        root->cursor->appendChildNode(text);
    }

    // Tell the input method when the cursor moves, so its candidate window
    // follows. This runs on the render thread while the GUI thread waits,
    // so the update goes out from the GUI thread afterwards.
    if (const QRectF r = imCursorRect(); r != m_imCursorRect) {
        m_imCursorRect = r;
        QMetaObject::invokeMethod(this, [this] { updateInputMethod(Qt::ImCursorRectangle); }, Qt::QueuedConnection);
    }
    return root;
}

// Where the preedit starts: at the cursor, moved left as far as it takes
// to fit in the pane, so composing at the right edge stays readable.
qreal TerminalItem::preeditX() const
{
    if (m_preedit.isEmpty())
        return m_cursorPos.x();
    const qreal w = QFontMetricsF(m_font).horizontalAdvance(m_preedit);
    return std::max<qreal>(0, std::min<qreal>(m_cursorPos.x(), width() - w));
}

// Where the input method puts its candidate window. Follows the preedit
// when it's moved left to fit.
QRectF TerminalItem::imCursorRect() const
{
    return QRectF(QPointF(preeditX(), m_cursorPos.y() + m_anchorOffset), QSizeF(m_cellWidth, m_cellHeight));
}

static bool debugInput()
{
    static const bool on = qEnvironmentVariableIsSet("LITTLE_ARMS_DEBUG");
    return on;
}

void TerminalItem::keyPressEvent(QKeyEvent *event)
{
    const quint32 evdev = event->nativeScanCode() > 8 ? event->nativeScanCode() - 8 : 0;
    if (debugInput())
        qInfo("key press scan=%u key=0x%x text=%s mods=0x%x repeat=%d", evdev, event->key(),
              qPrintable(event->text()), uint(event->modifiers()), event->isAutoRepeat());
    if (event->key() == Qt::Key_Control && !m_ctrlHeld) {
        m_ctrlHeld = true;
        updateHoverLink();
    }
    // The key the leader took keeps repeating while held; its repeats are
    // swallowed until it's released, in whatever pane has the keyboard by
    // then (the action may have moved it).
    if (event->isAutoRepeat() && isSwallowed(event)) {
        event->accept();
        return;
    }
    if (m_copy) {
        event->accept();
        if (!event->isAutoRepeat() || event->key() != Qt::Key_V)
            copyModeKey(event->key(), event->modifiers());
        if (!m_copy) {
            s_swallowedKey = event->key();
            s_swallowedScan = int(event->nativeScanCode());
        }
        return;
    }
    // A fresh press of it means it was released somewhere we didn't see
    // (in a field or overlay): stop swallowing.
    // (A held key's hold ends on its release, which the application filter
    // sees wherever it goes.)
    if (m_interceptKeys) {
        // A held key's repeats aren't a second press: holding the leader's
        // chord mustn't count as pressing it twice.
        if (!event->isAutoRepeat()) {
            switch (event->key()) {
            case Qt::Key_Shift: case Qt::Key_Control: case Qt::Key_Alt: case Qt::Key_AltGr: case Qt::Key_Meta:
                break;
            default:
                s_swallowedKey = event->key();
                s_swallowedScan = int(event->nativeScanCode());
            }
            m_passIntercepted = false;
            emit interceptedKey(event->text(), event->key(), int(event->modifiers()));
        }
        // The leader's own chord pressed again is for the program: typed
        // below like any key.
        if (!m_passIntercepted) {
            event->accept();
            return;
        }
        m_passIntercepted = false;
    }

    // Some Qt platforms deliver dead keys as key events, others send the
    // composed text via inputMethodEvent. Never send the accent as a raw
    // physical key to an application requesting Kitty's report-all mode.
    if (event->key() >= Qt::Key_Dead_Grave && event->key() <= Qt::Key_Dead_Longsolidusoverlay) {
        m_deadKey = true;
        event->accept();
        return;
    }

    // Typing clears the selection, as in Ghostty. Modifiers alone don't, so
    // Shift can still extend it.
    switch (event->key()) {
    case Qt::Key_Shift: case Qt::Key_Control: case Qt::Key_Alt: case Qt::Key_AltGr: case Qt::Key_Meta:
    case Qt::Key_Super_L: case Qt::Key_Super_R: case Qt::Key_CapsLock: case Qt::Key_NumLock:
    case Qt::Key_ScrollLock: case Qt::Key_Hyper_L: case Qt::Key_Hyper_R:
        break;
    default:
        clearSelection();
    }

    QString text = event->text();
    if (!text.isEmpty() && (text.at(0).unicode() < 0x20 || text.at(0).unicode() == 0x7f))
        text.clear();
    const Qt::KeyboardModifiers mods = event->modifiers() & ~Qt::KeypadModifier;
    const QString rawText = event->text();
    const bool typesChar = !rawText.isEmpty() && rawText.at(0).unicode() >= 0x20 && rawText.at(0).unicode() != 0x7f;
    if ((m_deadKey || event->key() == Qt::Key_unknown) && typesChar &&
        !(mods & (Qt::ControlModifier | Qt::AltModifier | Qt::MetaModifier))) {
        m_deadKey = false;
        scrollToBottom();
        emit textInput(text);
        event->accept();
        return;
    }
    if (event->key() != Qt::Key_Shift && event->key() != Qt::Key_AltGr)
        m_deadKey = false;
    // Keypad keys go by what the keypad typed, which Num Lock decides: End
    // is numpad_end and 1 is numpad_1, never the main row's key.
    const char *keypad = (event->modifiers() & Qt::KeypadModifier) ? keypadKeyName(event->key()) : nullptr;

    // AltGr (ISO_Level3_Shift) took the text from the key's third level: @
    // from Q on German. XCB reports it as GroupSwitchModifier. Qt on Wayland
    // drops it from the modifiers, but the native ones are the compositor's
    // XKB mask, where LevelThree is Mod5, as it is in X's state.
    constexpr quint32 mod5Mask = 0x80;
    const bool altGr = (event->modifiers() & Qt::GroupSwitchModifier) || (event->nativeModifiers() & mod5Mask);

    // Whether this event's scancode is the key that made it. A virtual
    // keyboard (wtype, remote input) can map any keycode to anything. With
    // the keymap, the key's name and characters say; without one, text with
    // no scancode, or on a key that never types, is the tell. Either way it
    // goes for this event alone. A key missing from the tables above is no
    // such sign: it may be one they don't know.
    XkbKeymap &keymap = XkbKeymap::instance();
    const char32_t typed = typesChar ? char32_t(rawText.toUcs4().value(0)) : 0;
    bool scancodeTrusted = true;
    switch (keypad ? XkbKeymap::Trust::Trusted : keymap.scancodeTrust(evdev, typed)) {
    case XkbKeymap::Trust::Trusted: break;
    case XkbKeymap::Trust::Untrusted: scancodeTrusted = false; break;
    case XkbKeymap::Trust::NoKeymap: scancodeTrusted = !(typesChar && (evdev == 0 || neverTypesCharacter(evdev))); break;
    }

    // The layout's character for the key with no modifiers, Kitty's primary
    // key code. Ghostty reads it from level zero of the active layout in the
    // keymap, and so does this when there is one: z for Shift+Z, Alt+Z and
    // AltGr+Z on QWERTZ, ß for Shift+ß on German, é for AltGr+2 on French.
    // Keys with no character there (Escape, a dead key) go by the guesses
    // below, as do keypad keys, whose level zero Num Lock turns around.
    const char32_t keymapUnshifted = (scancodeTrusted && !keypad) ? keymap.levelZero(evdev) : 0;
    const bool fromKeymap = keymapUnshifted >= 0x20 && keymapUnshifted != 0x7f;

    // Without a keymap, guess. Each key's character with no modifiers, for
    // AltGr chords to report instead of their symbol.
    if (!fromKeymap && typesChar && evdev && !mods && !altGr && !keypad)
        m_levelZero.insert(evdev, QChar::toLower(typed));
    // Alt leaves the character alone, and Shift on a letter only changes its
    // case (Caps Lock can flip it either way). Shift on anything else (? from
    // ß) hides the unshifted character, so that falls back to the US one. So
    // does AltGr, unless the key has typed on its own already.
    uint32_t unshifted = usUnshifted(evdev);
    if (fromKeymap) {
        unshifted = keymapUnshifted;
    } else if (altGr) {
        unshifted = m_levelZero.value(evdev, unshifted);
    } else if (!text.isEmpty()) {
        const char32_t first = char32_t(text.toUcs4().value(0));
        const bool cased = QChar::isLetter(first) && QChar::toLower(first) != QChar::toUpper(first);
        if (!(mods & Qt::ShiftModifier) || cased)
            unshifted = QChar::toLower(first);
    } else if (event->key() >= Qt::Key_A && event->key() <= Qt::Key_Z) {
        unshifted = char32_t('a' + (event->key() - Qt::Key_A));
    }

    const char *name = physicalKeyName(evdev);
    // The layout's ASCII character for a Ctrl chord, which Rex makes the
    // control byte from.
    char32_t ctrlChar = 0;
    const bool physicalPrintable = typesCharacter(evdev);
    if (keypad) {
        name = keypad;
    } else if (typesChar && (!physicalPrintable || !scancodeTrusted)) {
        name = keyForChar(typed);
    } else if (!typesChar) {
        // A key that types nothing goes by what the layout made it, when
        // that's another key: Caps Lock remapped to Escape (caps:escape) is
        // escape, or the program gets nothing. A modifier's keysym says its
        // side, so right Alt made right Ctrl (ctrl:ralt_rctrl) is
        // control_right: the event's own keysym (XKB's, on Wayland and X),
        // else the keymap's for a scancode we trust. Without either, one
        // that's still the same key keeps its side.
        uint32_t keysym = event->nativeVirtualKey();
        if (!keysym && scancodeTrusted)
            keysym = keymap.keysym(evdev);
        if (const char *sided = sidedModifierName(keysym))
            name = sided;
        else if (const char *logical = logicalKeyName(event->key());
                 logical && (!scancodeTrusted || !sameKeyKind(name, logical)))
            name = logical;
        else if (event->key() >= Qt::Key_A && event->key() <= Qt::Key_Z) {
            // Ctrl+letter types no text; check the scancode against the letter.
            const char32_t letter = char32_t('a' + (event->key() - Qt::Key_A));
            if (!scancodeTrusted || !physicalPrintable)
                name = keyForChar(letter);
            // The layout's letter, not the physical key's: on QWERTZ the key
            // in US Y's place is Z, and Ctrl+Z there must send ^Z.
            if (!altGr && !fromKeymap)
                unshifted = letter;
            ctrlChar = (mods & Qt::ShiftModifier) ? letter - 'a' + 'A' : letter;
        }
    }
    // Ctrl+punctuation and Ctrl+digit: the text is a control byte (Ctrl+_
    // types 0x1f) or gets dropped below, so take the character from Qt's
    // logical key. Ctrl+Shift+Minus is _ on US and Ctrl+Shift+7 is / on
    // German, and both must reach Rex as that character to send ^_.
    const int qtKey = event->key();
    if (!keypad && !ctrlChar && (mods & Qt::ControlModifier) && qtKey > 0x20 && qtKey < 0x7f
        && !(qtKey >= Qt::Key_A && qtKey <= Qt::Key_Z)) {
        ctrlChar = char32_t(qtKey);
        if (!scancodeTrusted || !physicalPrintable)
            name = keyForChar(ctrlChar);
        if (!(mods & (Qt::ShiftModifier | Qt::AltModifier)) && !altGr && !fromKeymap)
            unshifted = ctrlChar;
    }
    if (typesChar && unshifted == 0 && !altGr)
        unshifted = QChar::toLower(char32_t(rawText.toUcs4().value(0)));

    // With Ctrl, the text is the layout's character, as Ghostty passes it:
    // the encoder makes the control byte from it, and only falls back to the
    // physical key (right for Cyrillic layouts) without one.
    QString keyText = (mods & (Qt::ControlModifier | Qt::MetaModifier)) ? QString() : text;
    const bool sendCtrlChar = ctrlChar && (mods & Qt::ControlModifier) && !(mods & Qt::MetaModifier);
    if (sendCtrlChar)
        keyText = QString(QChar(char16_t(ctrlChar)));
    // Shift made the character when it isn't a letter (_ from -), as
    // Ghostty's consumed mods say.
    const bool shiftMadeIt = (mods & Qt::ShiftModifier)
        && (!text.isEmpty() || (sendCtrlChar && !(ctrlChar >= 'A' && ctrlChar <= 'Z')));

    // Caps Lock and Num Lock, which Kitty's protocol reports in every key's
    // modifiers. The keymap's state has them; without one, the native
    // modifiers are the XKB mask on Wayland and X's state on XCB, where
    // Lock is 0x2 and Num Lock is Mod2.
    bool capsLock = false;
    bool numLock = false;
    if (const auto locks = keymap.locks()) {
        capsLock = locks->caps;
        numLock = locks->num;
    } else {
        constexpr quint32 lockMask = 0x2, mod2Mask = 0x10;
        capsLock = event->nativeModifiers() & lockMask;
        numLock = event->nativeModifiers() & mod2Mask;
    }

    QJsonObject key;
    key[u"key"] = QString::fromLatin1(name);
    key[u"mods"] = modsString(mods, capsLock, numLock);
    key[u"consumed_mods"] = shiftMadeIt ? QStringLiteral("shift") : QString();
    key[u"text"] = keyText;
    key[u"unshifted_codepoint"] = qint64(unshifted);
    key[u"composing"] = false;
    key[u"action"] = event->isAutoRepeat() ? QStringLiteral("repeat") : QStringLiteral("press");

    // A modifier on its own (Ctrl held to click a link in scrollback, say)
    // types nothing, so the view stays where it is, as in Ghostty.
    switch (event->key()) {
    case Qt::Key_Control:
    case Qt::Key_Shift:
    case Qt::Key_Alt:
    case Qt::Key_AltGr:
    case Qt::Key_Meta:
    case Qt::Key_Super_L:
    case Qt::Key_Super_R:
    case Qt::Key_Hyper_L:
    case Qt::Key_Hyper_R:
    case Qt::Key_CapsLock:
    case Qt::Key_NumLock:
    case Qt::Key_ScrollLock:
        break;
    default:
        scrollToBottom();
    }
    emit keyInput(QString::fromUtf8(QJsonDocument(key).toJson(QJsonDocument::Compact)));
    event->accept();
}

int TerminalItem::s_swallowedKey = 0;
int TerminalItem::s_swallowedScan = 0;

void TerminalItem::keyReleaseEvent(QKeyEvent *event)
{
    if (!event->isAutoRepeat() && isSwallowed(event))
        clearSwallowed();
    if (event->key() == Qt::Key_Control && m_ctrlHeld) {
        m_ctrlHeld = false;
        updateHoverLink();
    }
    event->accept();
}

void TerminalItem::inputMethodEvent(QInputMethodEvent *event)
{
    m_deadKey = false;
    if (m_copy) {
        event->accept();
        return;
    }
    if (debugInput())
        qInfo("im commit=%s preedit=%s", qPrintable(event->commitString()), qPrintable(event->preeditString()));
    // With an input method (fcitx5), ordinary keys can arrive as commits, so
    // a waiting leader has to see them here too.
    // One character is a key (key 0: from the input method, so the text
    // decides); more is composed text, which ends the leader with no action
    // and is typed as usual.
    if (m_interceptKeys && !event->commitString().isEmpty()) {
        const QString text = event->commitString();
        m_preedit.clear();
        if (text.toUcs4().size() == 1) {
            emit interceptedKey(text, 0, 0);
            event->accept();
            return;
        }
        emit interceptedKey(QString(), 0, 0);
    }
    // IMEs can revise an already committed suffix (e.g. Vietnamese tone
    // marks). Only a range ending at the caret maps to terminal backspaces.
    // Send actual keys so Rex encodes them for the current keyboard mode.
    const int replace = event->replacementLength();
    const bool erase = replace > 0 && replace <= 128 && event->replacementStart() == -replace;
    if (erase || !event->commitString().isEmpty()) {
        // Committed text is typing, so it clears the selection too.
        clearSelection();
        scrollToBottom();
        if (erase) {
            const auto backspace = QStringLiteral(R"({"key":"backspace","mods":"","consumed_mods":"","text":"","unshifted_codepoint":0,"composing":false,"action":"press"})");
            for (int i = 0; i < replace; ++i)
                emit keyInput(backspace);
        }
        if (!event->commitString().isEmpty())
            emit textInput(event->commitString());
    }
    const QString preedit = event->preeditString();
    // Composing is typing: it brings back the live view, where the preedit
    // draws at the cursor.
    if (!preedit.isEmpty())
        scrollToBottom();
    if (preedit != m_preedit) {
        m_preedit = preedit;
        // preeditX() moves with the preedit's width.
        updateInputMethod(Qt::ImCursorRectangle);
    }
    update();
    event->accept();
}

QVariant TerminalItem::inputMethodQuery(Qt::InputMethodQuery query) const
{
    switch (query) {
    case Qt::ImEnabled:
        return true;
    case Qt::ImCursorRectangle:
        return imCursorRect();
    case Qt::ImFont:
        return m_font;
    case Qt::ImHints:
        return int(Qt::ImhNoPredictiveText | Qt::ImhNoAutoUppercase);
    default:
        return QQuickItem::inputMethodQuery(query);
    }
}

void TerminalItem::wheelEvent(QWheelEvent *event)
{
    if (!m_core) return;
    emit scrolled();
    bool tracking = false;
    // Alternate scroll (mode 1007, on by default): in the alternate screen,
    // with no mouse reporting, the wheel sends cursor keys, as in Ghostty.
    // It's how the wheel scrolls less and man.
    bool alternateScroll = false;
    bool applicationCursor = false;
    {
        std::lock_guard lock(m_core->mutex);
        if (GhosttyTerminal t = m_core->terminal) {
            ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_MOUSE_TRACKING, &tracking);
            GhosttyTerminalScreen screen = GHOSTTY_TERMINAL_SCREEN_PRIMARY;
            ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_ACTIVE_SCREEN, &screen);
            if (!tracking && screen == GHOSTTY_TERMINAL_SCREEN_ALTERNATE) {
                GhosttyTerminalModeConfig altScroll{GHOSTTY_MODE_MOUSE_ALTERNATE_SCROLL, false};
                alternateScroll = ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_MODE, &altScroll) == GHOSTTY_SUCCESS
                    && altScroll.value;
                GhosttyTerminalModeConfig cursorKeys{GHOSTTY_MODE_CURSOR_KEYS, false};
                applicationCursor = ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_MODE, &cursorKeys) == GHOSTTY_SUCCESS
                    && cursorKeys.value;
            }
        }
    }

    // Precision touchpads send one scroll phase per swipe. Leave both axes
    // to programs that have asked for mouse events.
    if (event->phase() == Qt::ScrollBegin || event->phase() == Qt::ScrollEnd) {
        m_swipeDistance = 0;
        m_swiped = false;
    }
    if (!tracking && !m_swiped && event->phase() == Qt::ScrollUpdate
        && std::abs(event->pixelDelta().x()) > std::abs(event->pixelDelta().y()) * 2) {
        m_swipeDistance += event->pixelDelta().x();
        if (std::abs(m_swipeDistance) >= 100) {
            m_swiped = true;
            emit sideSwipe(m_swipeDistance > 0, event->modifiers().testFlag(Qt::AltModifier));
        }
    }

    // Lines and columns to scroll, down and right positive: notched wheels
    // report 120 per notch, touchpads pixels. A notch is three lines, or
    // one column, as in Ghostty.
    qreal lines = 0;
    qreal cols = 0;
    if (!event->pixelDelta().isNull()) {
        lines = -event->pixelDelta().y() / m_cellHeight;
        cols = -event->pixelDelta().x() / m_cellWidth;
    } else {
        lines = -event->angleDelta().y() / 120.0 * 3;
        cols = -event->angleDelta().x() / 120.0;
    }
    m_wheelAccum += lines;
    m_wheelAccumX += cols;
    const int dy = int(m_wheelAccum);
    const int dx = int(m_wheelAccumX);
    m_wheelAccum -= dy;
    m_wheelAccumX -= dx;
    if (dy == 0 && dx == 0) {
        event->accept();
        return;
    }

    if (m_copy) {
        if (dy) copyModeKey(0, event->modifiers(), dy);
    } else if (tracking) {
        clearSelection();
        // One event per axis: Rex reports one wheel button for each, and
        // only the vertical one when both are set.
        const QPointF p = event->position();
        const qreal adjY = std::max<qreal>(0.0, p.y() - m_anchorOffset);
        const QPoint pixel = devicePixel(p);
        const auto send = [&](int deltaX, int deltaY) {
            QJsonObject payload;
            payload[u"delta_x"] = deltaX;
            payload[u"delta_y"] = deltaY;
            payload[u"delta_z"] = 0;
            payload[u"delta_mode"] = QStringLiteral("line");
            payload[u"x"] = std::clamp(int(p.x() / m_cellWidth), 0, qMax(0, m_columns - 1));
            payload[u"y"] = std::clamp(int(adjY / m_cellHeight), 0, qMax(0, m_rows - 1));
            // The pixel too, as clicks have it, for SGR-pixels (1016).
            // Without it Rex guesses one from the cell.
            payload[u"pixel"] = QJsonObject{{u"x"_s, pixel.x()}, {u"y"_s, pixel.y()}};
            payload[u"mods"] = modsString(event->modifiers());
            emit wheelInput(QString::fromUtf8(QJsonDocument(payload).toJson(QJsonDocument::Compact)));
        };
        if (dy)
            send(0, dy);
        if (dx)
            send(dx, 0);
    } else if (alternateScroll) {
        // Up or Down for each line, in the cursor-key mode the program set,
        // written as-is like Ghostty does, so key bindings and the Kitty
        // protocol leave them alone. Sideways scrolling sends nothing.
        if (dy) {
            const QString seq = applicationCursor ? (dy < 0 ? u"\x1bOA"_s : u"\x1bOB"_s)
                                                  : (dy < 0 ? u"\x1b[A"_s : u"\x1b[B"_s);
            clearSelection();
            emit paneText(seq.repeated(std::abs(dy)));
        }
    } else if (dy) {
        {
            std::lock_guard lock(m_core->mutex);
            if (m_core->terminal) {
                GhosttyTerminalScrollViewport delta{};
                delta.tag = GHOSTTY_TERMINAL_SCROLL_VIEWPORT_DELTA;
                delta.value.delta = dy;
                ghostty_terminal_scroll_viewport(m_core->terminal, delta);
            }
        }
        // A different line is under the pointer now.
        updateHoverLink();
    }
    update();
    event->accept();
}

int TerminalItem::mouseMode() const
{
    if (!m_core)
        return 0;
    std::lock_guard lock(m_core->mutex);
    if (!m_core->terminal)
        return 0;
    for (const GhosttyMode mode : {GHOSTTY_MODE_MOUSE_EVENT_ANY, GHOSTTY_MODE_MOUSE_EVENT_BUTTON, GHOSTTY_MODE_MOUSE_EVENT_NORMAL,
                                   GHOSTTY_MODE_MOUSE_EVENT_X10}) {
        GhosttyTerminalModeConfig query{mode, false};
        if (ghostty_terminal_get(m_core->terminal, GHOSTTY_TERMINAL_DATA_MODE, &query) == GHOSTTY_SUCCESS
            && query.value)
            return ghostty_mode_value(mode);
    }
    return 0;
}

bool TerminalItem::mousePixels() const
{
    if (!m_core)
        return false;
    std::lock_guard lock(m_core->mutex);
    GhosttyTerminalModeConfig query{GHOSTTY_MODE_MOUSE_FORMAT_SGR_PIXELS, false};
    return m_core->terminal
        && ghostty_terminal_get(m_core->terminal, GHOSTTY_TERMINAL_DATA_MODE, &query) == GHOSTTY_SUCCESS
        && query.value;
}

QPoint TerminalItem::devicePixel(QPointF pos) const
{
    const qreal dpr = window() ? window()->effectiveDevicePixelRatio() : 1.0;
    return QPoint(int(std::max(0.0, pos.x()) * dpr), int(std::max(0.0, pos.y() - m_anchorOffset) * dpr));
}

bool TerminalItem::mouseMoved(QPointF pos) const
{
    // As in Ghostty, motion reports once per cell, but every pixel counts
    // to a program tracking pixels.
    if (mousePixels())
        return devicePixel(pos) != m_lastMousePixel;
    const int col = std::clamp(int(pos.x() / m_cellWidth), 0, qMax(0, m_columns - 1));
    const int row = std::clamp(int(std::max(0.0, pos.y() - m_anchorOffset) / m_cellHeight), 0, qMax(0, m_rows - 1));
    return QPoint(col, row) != m_lastMouseCell;
}

static const char *mouseButtonName(Qt::MouseButton button)
{
    switch (button) {
    case Qt::LeftButton: return "left";
    case Qt::RightButton: return "right";
    case Qt::MiddleButton: return "middle";
    default: return "unknown";
    }
}

// Rex's mouse payload: the cell, the pixel (device pixels, like the cell
// size we send with resize), the button, and the buttons still held after
// this event. Rex encodes it for the program in whatever format it asked for.
void TerminalItem::sendMouse(const char *action, Qt::MouseButton button, Qt::MouseButtons held, QPointF pos,
                             Qt::KeyboardModifiers mods)
{
    const int col = std::clamp(int(pos.x() / m_cellWidth), 0, qMax(0, m_columns - 1));
    const int row = std::clamp(int(std::max(0.0, pos.y() - m_anchorOffset) / m_cellHeight), 0, qMax(0, m_rows - 1));
    m_lastMouseCell = QPoint(col, row);
    m_lastMousePos = pos;
    const QPoint pixel = devicePixel(pos);
    m_lastMousePixel = pixel;

    QJsonObject buttons;
    for (const Qt::MouseButton b : {Qt::LeftButton, Qt::RightButton, Qt::MiddleButton}) {
        if (held & b)
            buttons[QString::fromLatin1(mouseButtonName(b))] = true;
    }
    QJsonObject payload;
    payload[u"action"] = QString::fromLatin1(action);
    payload[u"button"] = QString::fromLatin1(mouseButtonName(button));
    payload[u"buttons"] = buttons.isEmpty() ? QJsonValue() : QJsonValue(buttons);
    payload[u"x"] = col;
    payload[u"y"] = row;
    payload[u"pixel"] = QJsonObject{{u"x"_s, pixel.x()}, {u"y"_s, pixel.y()}};
    payload[u"mods"] = modsString(mods);
    emit mouseInput(QString::fromUtf8(QJsonDocument(payload).toJson(QJsonDocument::Compact)));
}

GhosttySelectionGesture TerminalItem::gestureLocked()
{
    if (m_gesture && m_gestureSerial != m_core->terminalSerial) {
        // Its terminal was replaced and freed, and its tracked pin with it.
        ghostty_selection_gesture_free(m_gesture, nullptr);
        m_gesture = nullptr;
    }
    if (!m_gesture && ghostty_selection_gesture_new(nullptr, &m_gesture) != GHOSTTY_SUCCESS)
        m_gesture = nullptr;
    m_gestureSerial = m_core->terminalSerial;
    return m_gesture;
}

void TerminalItem::dropGestureLocked()
{
    if (!m_gesture)
        return;
    const bool alive = m_core && m_core->terminal && m_gestureSerial == m_core->terminalSerial;
    ghostty_selection_gesture_free(m_gesture, alive ? m_core->terminal : nullptr);
    m_gesture = nullptr;
}

// What a drag needs to place the selection within a cell and to know when
// the pointer has left the top or bottom, in device pixels.
static GhosttySelectionGestureGeometry gestureGeometry(GhosttyTerminal t, qreal cellWidth, qreal height, qreal dpr)
{
    GhosttySelectionGestureGeometry geometry{};
    geometry.columns = std::max<uint32_t>(1, gridSize(t).cols);
    geometry.cell_width = std::max<uint32_t>(1, uint32_t(std::lround(cellWidth * dpr)));
    geometry.padding_left = 0;
    geometry.screen_height = std::max<uint32_t>(1, uint32_t(std::lround(height * dpr)));
    return geometry;
}

// A left press: start a selection gesture (a single click clears the
// selection, a double selects a word, a triple a line), or with Shift and
// a selection already there, move its far end here.
void TerminalItem::selectPress(QPointF pos, bool extend)
{
    if (!m_core)
        return;
    pos.setY(pos.y() - m_anchorOffset);
    const qreal dpr = window() ? window()->effectiveDevicePixelRatio() : 1.0;
    {
        std::lock_guard lock(m_core->mutex);
        GhosttyTerminal t = m_core->terminal;
        GhosttyPointCoordinate cell{};
        GhosttyGridRef ref{};
        if (!t || !viewportCell(t, pos, m_cellWidth, m_cellHeight, cell) || !viewportRef(t, cell, ref))
            return;
        GhosttySelection sel{};
        if (extend && ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_SELECTION, &sel) == GHOSTTY_SUCCESS) {
            sel.end = ref;
            ghostty_terminal_set(t, GHOSTTY_TERMINAL_OPT_SELECTION, &sel);
            if (GhosttySelectionGesture g = gestureLocked())
                ghostty_selection_gesture_reset(g, t);
            m_selectDrag = SelectDrag::Extend;
        } else {
            GhosttySelectionGesture g = gestureLocked();
            GhosttySelectionGestureEvent e = gestureEvent(m_pressEvent, GHOSTTY_SELECTION_GESTURE_EVENT_TYPE_PRESS);
            if (!g || !e)
                return;
            const GhosttySurfacePosition at{pos.x() * dpr, pos.y() * dpr};
            const double distance = m_cellWidth * dpr;
            const uint64_t time = monotonicNs();
            const uint64_t interval =
                uint64_t(std::max(1, QGuiApplication::styleHints()->mouseDoubleClickInterval())) * 1000000u;
            ghostty_selection_gesture_event_set(e, GHOSTTY_SELECTION_GESTURE_EVENT_OPT_REF, &ref);
            ghostty_selection_gesture_event_set(e, GHOSTTY_SELECTION_GESTURE_EVENT_OPT_POSITION, &at);
            ghostty_selection_gesture_event_set(e, GHOSTTY_SELECTION_GESTURE_EVENT_OPT_REPEAT_DISTANCE, &distance);
            ghostty_selection_gesture_event_set(e, GHOSTTY_SELECTION_GESTURE_EVENT_OPT_TIME_NS, &time);
            ghostty_selection_gesture_event_set(e, GHOSTTY_SELECTION_GESTURE_EVENT_OPT_REPEAT_INTERVAL_NS, &interval);
            const GhosttyResult r = ghostty_selection_gesture_event(g, t, e, &sel);
            ghostty_terminal_set(t, GHOSTTY_TERMINAL_OPT_SELECTION, r == GHOSTTY_SUCCESS ? &sel : nullptr);
            m_selectDrag = SelectDrag::Gesture;
        }
    }
    m_selectPos = pos;
    update();
}

void TerminalItem::selectDrag(QPointF pos)
{
    if (!m_core || m_selectDrag == SelectDrag::None)
        return;
    pos.setY(pos.y() - m_anchorOffset);
    m_selectPos = pos;
    const qreal dpr = window() ? window()->effectiveDevicePixelRatio() : 1.0;
    bool autoscroll = false;
    {
        std::lock_guard lock(m_core->mutex);
        GhosttyTerminal t = m_core->terminal;
        GhosttyPointCoordinate cell{};
        GhosttyGridRef ref{};
        if (!t || !viewportCell(t, pos, m_cellWidth, m_cellHeight, cell) || !viewportRef(t, cell, ref))
            return;
        GhosttySelection sel{};
        if (m_selectDrag == SelectDrag::Extend) {
            if (ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_SELECTION, &sel) == GHOSTTY_SUCCESS) {
                sel.end = ref;
                ghostty_terminal_set(t, GHOSTTY_TERMINAL_OPT_SELECTION, &sel);
            }
            // Past the top or bottom, scroll as a plain drag does.
            autoscroll = pos.y() < 0 || pos.y() >= height();
        } else {
            GhosttySelectionGesture g = gestureLocked();
            GhosttySelectionGestureEvent e = gestureEvent(m_dragEvent, GHOSTTY_SELECTION_GESTURE_EVENT_TYPE_DRAG);
            if (!g || !e)
                return;
            const GhosttySurfacePosition at{pos.x() * dpr, pos.y() * dpr};
            const GhosttySelectionGestureGeometry geometry = gestureGeometry(t, m_cellWidth, height(), dpr);
            ghostty_selection_gesture_event_set(e, GHOSTTY_SELECTION_GESTURE_EVENT_OPT_REF, &ref);
            ghostty_selection_gesture_event_set(e, GHOSTTY_SELECTION_GESTURE_EVENT_OPT_POSITION, &at);
            ghostty_selection_gesture_event_set(e, GHOSTTY_SELECTION_GESTURE_EVENT_OPT_GEOMETRY, &geometry);
            const GhosttyResult r = ghostty_selection_gesture_event(g, t, e, &sel);
            if (r == GHOSTTY_SUCCESS) {
                ghostty_terminal_set(t, GHOSTTY_TERMINAL_OPT_SELECTION, &sel);
            } else if (r == GHOSTTY_NO_VALUE) {
                // Back within the pressed cell, a cell drag selects nothing.
                // Word and line drags keep what they have.
                GhosttySelectionGestureBehavior behavior = GHOSTTY_SELECTION_GESTURE_BEHAVIOR_CELL;
                ghostty_selection_gesture_get(g, t, GHOSTTY_SELECTION_GESTURE_DATA_BEHAVIOR, &behavior);
                if (behavior == GHOSTTY_SELECTION_GESTURE_BEHAVIOR_CELL)
                    ghostty_terminal_set(t, GHOSTTY_TERMINAL_OPT_SELECTION, nullptr);
            }
            GhosttySelectionGestureAutoscroll direction = GHOSTTY_SELECTION_GESTURE_AUTOSCROLL_NONE;
            ghostty_selection_gesture_get(g, t, GHOSTTY_SELECTION_GESTURE_DATA_AUTOSCROLL, &direction);
            autoscroll = direction != GHOSTTY_SELECTION_GESTURE_AUTOSCROLL_NONE;
        }
    }
    if (!autoscroll)
        m_autoscroll.stop();
    else if (!m_autoscroll.isActive())
        m_autoscroll.start();
    update();
}

// While a drag holds the pointer past the top or bottom, scroll a row and
// carry the selection to the row now under the pointer.
void TerminalItem::selectAutoscroll()
{
    if (!m_core || m_selectDrag == SelectDrag::None) {
        m_autoscroll.stop();
        return;
    }
    const qreal dpr = window() ? window()->effectiveDevicePixelRatio() : 1.0;
    bool more = false;
    if (m_selectDrag == SelectDrag::Extend) {
        // A Shift drag has no gesture: scroll a row ourselves and move the
        // far end to the edge row under the pointer. The anchor stays put.
        const bool up = m_selectPos.y() < 0;
        more = up || m_selectPos.y() >= height();
        std::lock_guard lock(m_core->mutex);
        GhosttyTerminal t = m_core->terminal;
        GhosttySelection sel{};
        if (more && t && ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_SELECTION, &sel) == GHOSTTY_SUCCESS) {
            GhosttyTerminalScrollViewport delta{};
            delta.tag = GHOSTTY_TERMINAL_SCROLL_VIEWPORT_DELTA;
            delta.value.delta = up ? -1 : 1;
            ghostty_terminal_scroll_viewport(t, delta);
            GhosttyPointCoordinate cell{};
            GhosttyGridRef ref{};
            // Untracked refs only last until the terminal changes, so read
            // the selection again after the scroll.
            if (viewportCell(t, m_selectPos, m_cellWidth, m_cellHeight, cell) && viewportRef(t, cell, ref)
                && ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_SELECTION, &sel) == GHOSTTY_SUCCESS) {
                sel.end = ref;
                ghostty_terminal_set(t, GHOSTTY_TERMINAL_OPT_SELECTION, &sel);
            }
        } else {
            more = false;
        }
    } else {
        std::lock_guard lock(m_core->mutex);
        GhosttyTerminal t = m_core->terminal;
        GhosttyPointCoordinate cell{};
        GhosttySelectionGesture g = t ? gestureLocked() : nullptr;
        GhosttySelectionGestureEvent e = gestureEvent(m_tickEvent, GHOSTTY_SELECTION_GESTURE_EVENT_TYPE_AUTOSCROLL_TICK);
        if (g && e && viewportCell(t, m_selectPos, m_cellWidth, m_cellHeight, cell)) {
            const GhosttySurfacePosition at{m_selectPos.x() * dpr, m_selectPos.y() * dpr};
            const GhosttySelectionGestureGeometry geometry = gestureGeometry(t, m_cellWidth, height(), dpr);
            ghostty_selection_gesture_event_set(e, GHOSTTY_SELECTION_GESTURE_EVENT_OPT_VIEWPORT, &cell);
            ghostty_selection_gesture_event_set(e, GHOSTTY_SELECTION_GESTURE_EVENT_OPT_POSITION, &at);
            ghostty_selection_gesture_event_set(e, GHOSTTY_SELECTION_GESTURE_EVENT_OPT_GEOMETRY, &geometry);
            GhosttySelection sel{};
            if (ghostty_selection_gesture_event(g, t, e, &sel) == GHOSTTY_SUCCESS)
                ghostty_terminal_set(t, GHOSTTY_TERMINAL_OPT_SELECTION, &sel);
            GhosttySelectionGestureAutoscroll direction = GHOSTTY_SELECTION_GESTURE_AUTOSCROLL_NONE;
            ghostty_selection_gesture_get(g, t, GHOSTTY_SELECTION_GESTURE_DATA_AUTOSCROLL, &direction);
            more = direction != GHOSTTY_SELECTION_GESTURE_AUTOSCROLL_NONE;
        }
    }
    if (!more)
        m_autoscroll.stop();
    update();
}

// The end of a selecting press. What's selected goes to the primary
// selection, as on any Linux desktop, for a middle click to paste.
void TerminalItem::selectRelease(QPointF pos, bool inside)
{
    pos.setY(pos.y() - m_anchorOffset);
    m_autoscroll.stop();
    const SelectDrag was = m_selectDrag;
    m_selectDrag = SelectDrag::None;
    if (!m_core || was == SelectDrag::None)
        return;
    QString text;
    {
        std::lock_guard lock(m_core->mutex);
        GhosttyTerminal t = m_core->terminal;
        if (!t)
            return;
        GhosttySelectionGesture g = was == SelectDrag::Gesture ? gestureLocked() : nullptr;
        GhosttySelectionGestureEvent e = gestureEvent(m_releaseEvent, GHOSTTY_SELECTION_GESTURE_EVENT_TYPE_RELEASE);
        if (g && e) {
            GhosttyPointCoordinate cell{};
            GhosttyGridRef ref{};
            const bool onCell =
                inside && viewportCell(t, pos, m_cellWidth, m_cellHeight, cell) && viewportRef(t, cell, ref);
            ghostty_selection_gesture_event_set(e, GHOSTTY_SELECTION_GESTURE_EVENT_OPT_REF, onCell ? &ref : nullptr);
            ghostty_selection_gesture_event(g, t, e, nullptr);
        }
        text = selectedText(t);
    }
    QClipboard *clipboard = QGuiApplication::clipboard();
    if (!text.isEmpty() && clipboard->supportsSelection())
        clipboard->setText(text, QClipboard::Selection);
    if (m_copyOnSelect && !text.isEmpty()) {
        clipboard->setText(text, QClipboard::Clipboard);
        emit copied();
    }
}

void TerminalItem::mousePressEvent(QMouseEvent *event)
{
    leaveCopyMode();
    forceActiveFocus(Qt::MouseFocusReason);
    emit pressed();
    // A reported button that isn't held anymore, or is being pressed again,
    // lost its release somewhere; don't send one later for this press.
    m_reportedButtons &= event->buttons() & ~event->button();
    // Ctrl+click opens a link, and never reaches a program tracking the mouse.
    if (event->button() == Qt::LeftButton && (event->modifiers() & Qt::ControlModifier)) {
        if (const QString url = linkAt(event->position(), nullptr); !url.isEmpty()) {
            emit linkActivated(url);
            event->accept();
            return;
        }
    }
    // Like other terminals, Shift keeps the mouse for us (and the menu)
    // even while a program is tracking it.
    if (!(event->modifiers() & Qt::ShiftModifier) && mouseMode() != 0) {
        m_reportedButtons |= event->button();
        sendMouse("press", event->button(), event->buttons() & m_reportedButtons, event->position(),
                  event->modifiers());
        // The program has the mouse, so no click sequence carries on past it.
        if (m_core) {
            std::lock_guard lock(m_core->mutex);
            if (m_gesture && m_core->terminal)
                ghostty_selection_gesture_reset(gestureLocked(), m_core->terminal);
        }
        event->accept();
        return;
    }
    if (event->button() == Qt::LeftButton) {
        selectPress(event->position(), event->modifiers() & Qt::ShiftModifier);
    } else if (event->button() == Qt::MiddleButton) {
        QClipboard *clipboard = QGuiApplication::clipboard();
        const QString text = clipboard->supportsSelection() ? clipboard->text(QClipboard::Selection) : QString();
        if (!text.isEmpty())
            emit pasteRequested(text);
    } else if (event->button() == Qt::RightButton)
        emit contextMenuRequested(event->position().x(), event->position().y());
    event->accept();
}

void TerminalItem::mouseReleaseEvent(QMouseEvent *event)
{
    if (m_reportedButtons & event->button()) {
        m_reportedButtons &= ~event->button();
        sendMouse("release", event->button(), event->buttons() & m_reportedButtons, event->position(),
                  event->modifiers());
    } else if (event->button() == Qt::LeftButton && m_selectDrag != SelectDrag::None) {
        selectRelease(event->position(), boundingRect().contains(event->position()));
    }
    event->accept();
}

void TerminalItem::mouseMoveEvent(QMouseEvent *event)
{
    // A drag: button-event (1002) and any-event (1003) tracking report it,
    // once per cell (or pixel), with only the buttons the program saw
    // pressed. One that opened a link, or made a selection, stays ours.
    const Qt::MouseButtons reported = event->buttons() & m_reportedButtons;
    if (reported && !(event->modifiers() & Qt::ShiftModifier) && mouseMode() >= 1002) {
        if (mouseMoved(event->position()))
            sendMouse("motion", Qt::NoButton, reported, event->position(), event->modifiers());
    } else if (m_selectDrag != SelectDrag::None && (event->buttons() & Qt::LeftButton)) {
        selectDrag(event->position());
    }
    event->accept();
}

void TerminalItem::releaseForwardedButtons()
{
    for (const Qt::MouseButton b : {Qt::LeftButton, Qt::RightButton, Qt::MiddleButton}) {
        if (m_reportedButtons & b) {
            m_reportedButtons &= ~b;
            sendMouse("release", b, m_reportedButtons, m_lastMousePos, {});
        }
    }
}

// The press lost its grab (a popup, a window change, the item disabled):
// its release won't come here. Release what the program saw pressed, where
// it last saw the pointer, and end a drag there.
void TerminalItem::mouseUngrabEvent()
{
    releaseForwardedButtons();
    if (m_selectDrag != SelectDrag::None)
        selectRelease(m_selectPos, false);
    QQuickItem::mouseUngrabEvent();
}

void TerminalItem::hoverEnterEvent(QHoverEvent *event)
{
    m_hovering = true;
    m_hoverPos = event->position();
    m_ctrlHeld = event->modifiers() & Qt::ControlModifier;
    updateHoverLink();
    QQuickItem::hoverEnterEvent(event);
}

void TerminalItem::hoverLeaveEvent(QHoverEvent *event)
{
    m_hovering = false;
    updateHoverLink();
    QQuickItem::hoverLeaveEvent(event);
}

void TerminalItem::hoverMoveEvent(QHoverEvent *event)
{
    m_hovering = true;
    m_hoverPos = event->position();
    m_ctrlHeld = event->modifiers() & Qt::ControlModifier;
    updateHoverLink();
    // Motion with nothing held goes only to any-event (1003) tracking.
    if (!(event->modifiers() & Qt::ShiftModifier) && mouseMode() == 1003) {
        if (mouseMoved(event->position()))
            sendMouse("motion", Qt::NoButton, Qt::NoButton, event->position(), event->modifiers());
    }
    QQuickItem::hoverMoveEvent(event);
}

static QByteArray hyperlinkAt(GhosttyTerminal t, GhosttyPointCoordinate cell)
{
    GhosttyGridRef ref{};
    size_t len = 0;
    if (!viewportRef(t, cell, ref)
        || ghostty_grid_ref_hyperlink_uri(&ref, nullptr, 0, &len) != GHOSTTY_OUT_OF_SPACE || len == 0)
        return {};
    QByteArray uri(qsizetype(len), Qt::Uninitialized);
    if (ghostty_grid_ref_hyperlink_uri(&ref, reinterpret_cast<uint8_t *>(uri.data()), len, &len) != GHOSTTY_SUCCESS)
        return {};
    uri.truncate(qsizetype(len));
    return uri;
}

// A cell by screen coordinates: scrollback and the active area, whatever
// the viewport shows.
static bool screenRef(GhosttyTerminal t, GhosttyPointCoordinate cell, GhosttyGridRef &out)
{
    GhosttyPoint p{};
    p.tag = GHOSTTY_POINT_TAG_SCREEN;
    p.value.coordinate = cell;
    out = {};
    return ghostty_terminal_grid_ref(t, p, &out) == GHOSTTY_SUCCESS;
}

// Whether `c` can't be part of a URL in the text, so one ends before it.
// The same set the link pattern excludes (`[^\s<>"'`]`, whose \s is ASCII
// whitespace only), so a no-break space can't end a run here while the
// pattern carries the URL across it.
static bool endsUrl(QChar c)
{
    const char16_t u = c.unicode();
    return u == u' ' || (u >= u'\t' && u <= u'\r') || QStringView(u"<>\"'`").contains(c);
}

// Whether screen row `row` soft-wraps onto the next. Nullopt if it can't be read.
static std::optional<bool> rowWraps(GhosttyTerminal t, uint32_t row)
{
    GhosttyGridRef ref{};
    GhosttyRow raw = 0;
    bool wraps = false;
    if (!screenRef(t, {0, row}, ref) || ghostty_grid_ref_row(&ref, &raw) != GHOSTTY_SUCCESS
        || ghostty_row_get(raw, GHOSTTY_ROW_DATA_WRAP, &wraps) != GHOSTTY_SUCCESS)
        return std::nullopt;
    return wraps;
}

// The text of the cell at screen (col, row): its grapheme, a space for an
// empty cell, or nothing for a wide character's spacer. Nullopt if it can't
// be read.
static std::optional<QString> cellText(GhosttyTerminal t, int col, int64_t row)
{
    GhosttyGridRef ref{};
    GhosttyCell raw = 0;
    GhosttyCellWide wide = GHOSTTY_CELL_WIDE_NARROW;
    if (!screenRef(t, {uint16_t(col), uint32_t(row)}, ref) || ghostty_grid_ref_cell(&ref, &raw) != GHOSTTY_SUCCESS)
        return std::nullopt;
    ghostty_cell_get(raw, GHOSTTY_CELL_DATA_WIDE, &wide);
    if (wide == GHOSTTY_CELL_WIDE_SPACER_TAIL || wide == GHOSTTY_CELL_WIDE_SPACER_HEAD)
        return QString();
    uint32_t cps[16];
    size_t n = 0;
    const GhosttyResult got = ghostty_grid_ref_graphemes(&ref, cps, 16, &n);
    return got == GHOSTTY_SUCCESS && n > 0 ? QString::fromUcs4(reinterpret_cast<const char32_t *>(cps), qsizetype(n))
                                           : QStringLiteral(" ");
}

bool TerminalItem::enterCopyMode()
{
    if (m_copy) return true;
    if (!m_core || m_selectDrag != SelectDrag::None) return false;
    {
        std::lock_guard lock(m_core->mutex);
        auto mode = std::make_unique<CopyMode>();
        const auto t = m_core->terminal;
        GhosttyTerminalScrollbar bar{};
        uint16_t x = 0, y = 0;
        if (!t || ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_SCROLLBAR, &bar) != GHOSTTY_SUCCESS
            || !bar.len || ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_ACTIVE_SCREEN, &mode->screen) != GHOSTTY_SUCCESS)
            return false;
        mode->serial = m_core->terminalSerial;
        mode->atBottom = bar.offset + bar.len == bar.total;
        GhosttyPoint p{};
        p.tag = GHOSTTY_POINT_TAG_VIEWPORT;
        if (ghostty_terminal_grid_ref_track(t, p, &mode->origin) != GHOSTTY_SUCCESS) return false;
        if (mode->atBottom) {
            ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_CURSOR_X, &x);
            ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_CURSOR_Y, &y);
        }
        p.value.coordinate = {x, y};
        if (ghostty_terminal_grid_ref_track(t, p, &mode->cursor) != GHOSTTY_SUCCESS
            || ghostty_terminal_grid_ref_track(t, p, &mode->anchor) != GHOSTTY_SUCCESS)
            return false;
        ghostty_terminal_set(t, GHOSTTY_TERMINAL_OPT_SELECTION, nullptr);
        m_copy = std::move(mode);
    }
    m_deadKey = false;
    m_preedit.clear();
    update();
    emit copyModeChanged();
    return true;
}

void TerminalItem::leaveCopyMode(bool yank)
{
    if (!m_copy) return;
    QString text;
    {
        std::lock_guard lock(m_core->mutex);
        if (yank && m_copy->current(*m_core))
            text = selectedText(m_core->terminal);
        m_copy->restore(*m_core);
        m_copy.reset();
    }
    update();
    emit copyModeChanged();
    if (!text.isEmpty()) {
        copyText(text);
        emit copied();
    }
}

void TerminalItem::copyModeKey(int key, Qt::KeyboardModifiers mods, int wheelRows)
{
    const bool shift = mods.testFlag(Qt::ShiftModifier);
    const bool ctrl = mods.testFlag(Qt::ControlModifier);
    if (key == Qt::Key_Escape || key == Qt::Key_Q) return leaveCopyMode();
    if (key == Qt::Key_Return || key == Qt::Key_Enter || (key == Qt::Key_Y && !ctrl)
        || (key == Qt::Key_C && ctrl && shift))
        return leaveCopyMode(true);
    if (mods & (Qt::AltModifier | Qt::MetaModifier)) return;

    std::unique_lock lock(m_core->mutex);
    auto &mode = *m_copy;
    if (!mode.current(*m_core)) return;
    const auto t = m_core->terminal;
    const auto grid = gridSize(t);
    GhosttyTerminalScrollbar bar{};
    GhosttyPointCoordinate pos{}, anchor{};
    if (!grid.cols || !grid.rows || ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_SCROLLBAR, &bar) != GHOSTTY_SUCCESS
        || !bar.total || ghostty_tracked_grid_ref_point(mode.cursor, GHOSTTY_POINT_TAG_SCREEN, &pos) != GHOSTTY_SUCCESS)
        return;
    if (ghostty_tracked_grid_ref_point(mode.anchor, GHOSTTY_POINT_TAG_SCREEN, &anchor) != GHOSTTY_SUCCESS)
        mode.selection = CopyMode::None;
    const auto from = pos;
    const auto vertical = [&](int rows, bool scroll = false) {
        pos.y = uint32_t(std::clamp<int64_t>(int64_t(pos.y) + rows, 0, bar.total - 1));
        if (scroll) {
            GhosttyTerminalScrollViewport v{};
            v.tag = GHOSTTY_TERMINAL_SCROLL_VIEWPORT_DELTA;
            v.value.delta = rows;
            ghostty_terminal_scroll_viewport(t, v);
        }
    };
    const auto horizontal = [&](int step) {
        int x = pos.x + step;
        while (x >= 0 && x < grid.cols) {
            const auto cell = cellText(t, x, pos.y);
            if (!cell || !cell->isEmpty()) { pos.x = uint16_t(x); break; }
            x += step;
        }
    };

    bool motion = true;
    bool extend = shift;
    bool yank = false;
    if (wheelRows) {
        vertical(wheelRows, true);
    } else if (key == Qt::Key_V) {
        const auto kind = ctrl ? CopyMode::Rectangle : shift ? CopyMode::Line : CopyMode::Character;
        if (mode.selection == CopyMode::None) anchor = pos;
        mode.selection = mode.selection == kind ? CopyMode::None : kind;
        motion = false;
    } else if (key == Qt::Key_O && mode.selection != CopyMode::None) {
        std::swap(anchor, pos);
        motion = false;
    } else if (key == Qt::Key_G || (ctrl && (key == Qt::Key_Home || key == Qt::Key_End))) {
        const bool last = key == Qt::Key_G ? shift : key == Qt::Key_End;
        pos.y = last ? uint32_t(bar.total - 1) : 0;
        if (key == Qt::Key_G) extend = false;
    } else if (key == Qt::Key_PageUp || (ctrl && key == Qt::Key_B)) {
        vertical(-std::max(1, grid.rows - 1), true);
    } else if (key == Qt::Key_PageDown || (ctrl && key == Qt::Key_F)) {
        vertical(std::max(1, grid.rows - 1), true);
    } else if (ctrl && (key == Qt::Key_U || key == Qt::Key_D)) {
        vertical((key == Qt::Key_U ? -1 : 1) * std::max(1, grid.rows / 2), true);
    } else if (key == Qt::Key_Left || key == Qt::Key_H) {
        horizontal(-1);
    } else if (key == Qt::Key_Right || key == Qt::Key_L) {
        horizontal(1);
    } else if (key == Qt::Key_Up || key == Qt::Key_K) {
        vertical(-1);
    } else if (key == Qt::Key_Down || key == Qt::Key_J) {
        vertical(1);
    } else if (key == Qt::Key_Home || key == Qt::Key_0) {
        pos.x = 0;
    } else if (key == Qt::Key_End || key == Qt::Key_Dollar || (shift && key == Qt::Key_D)) {
        pos.x = grid.cols - 1;
        while (pos.x && cellText(t, pos.x, pos.y).value_or(QString()).trimmed().isEmpty()) --pos.x;
        if (key == Qt::Key_Dollar) extend = false;
        if (key == Qt::Key_D) {
            anchor = from;
            mode.selection = CopyMode::Character;
            yank = true;
        }
    } else return;

    // Shift selects only until the next unshifted motion. Visual modes
    // stay anchored until v toggles them off or the selection is copied.
    if (motion && mode.selection == CopyMode::None && extend) {
        mode.selection = CopyMode::Shift;
        anchor = from;
    } else if (motion && mode.selection == CopyMode::Shift && !extend) {
        mode.selection = CopyMode::None;
    }
    GhosttyPoint p{};
    p.tag = GHOSTTY_POINT_TAG_SCREEN;
    p.value.coordinate = pos;
    if (ghostty_tracked_grid_ref_set(mode.cursor, t, p) != GHOSTTY_SUCCESS) return;
    mode.reveal(t);
    GhosttySelection sel{};
    if (mode.selection != CopyMode::None) {
        p.value.coordinate = anchor;
        if (ghostty_tracked_grid_ref_set(mode.anchor, t, p) != GHOSTTY_SUCCESS) return;
        if (mode.selection == CopyMode::Line) {
            anchor.x = anchor.y <= pos.y ? 0 : grid.cols - 1;
            pos.x = anchor.y <= pos.y ? grid.cols - 1 : 0;
        }
        sel.rectangle = mode.selection == CopyMode::Rectangle;
        if (!screenRef(t, anchor, sel.start) || !screenRef(t, pos, sel.end)) return;
    }
    ghostty_terminal_set(t, GHOSTTY_TERMINAL_OPT_SELECTION, mode.selection == CopyMode::None ? nullptr : &sel);
    lock.unlock();
    if (yank) leaveCopyMode(true);
    else update();
}

// The URL characters on the rows above screen row `top`, back to the start
// of their run: the cell after something no URL can hold, or the start of
// the line. Row `top - 1` must wrap onto `top`. It reads at most
// kMaxRunCells cells, and nullopt means the run went on past them or a row
// couldn't be read.
static std::optional<QString> runAbove(GhosttyTerminal t, int64_t top, int cols)
{
    constexpr int kMaxRunCells = 512;
    int left = kMaxRunCells;
    QString run;
    for (int64_t r = top - 1; r >= 0; --r) {
        const std::optional<bool> wraps = rowWraps(t, uint32_t(r));
        if (!wraps)
            return std::nullopt;
        if (!*wraps)
            return run; // row r ends the line before
        for (int c = cols - 1; c >= 0; --c) {
            if (left-- == 0)
                return std::nullopt;
            const std::optional<QString> glyph = cellText(t, c, r);
            if (!glyph)
                return std::nullopt;
            if (std::any_of(glyph->cbegin(), glyph->cend(), endsUrl))
                return run;
            run.prepend(*glyph);
        }
    }
    return run; // the top of the scrollback
}

QString TerminalItem::linkAt(QPointF pos, std::vector<LinkSpan> *spans) const
{
    if (spans)
        spans->clear();
    if (!m_core || !boundingRect().contains(pos))
        return {};
    const qreal adjY = pos.y() - m_anchorOffset;
    if (adjY < 0)
        return {};
    const int col = int(pos.x() / m_cellWidth), row = int(adjY / m_cellHeight);
    std::lock_guard lock(m_core->mutex);
    GhosttyTerminal t = m_core->terminal;
    if (!t)
        return {};
    const GridSize grid = gridSize(t);
    if (col >= grid.cols || row >= grid.rows)
        return {};

    // An OSC 8 hyperlink: the run of cells on this row with the same URI.
    const GhosttyPointCoordinate here{uint16_t(col), uint32_t(row)};
    if (const QByteArray uri = hyperlinkAt(t, here); !uri.isEmpty()) {
        int first = col, last = col;
        while (first > 0 && hyperlinkAt(t, {uint16_t(first - 1), uint32_t(row)}) == uri)
            --first;
        while (last + 1 < grid.cols && hyperlinkAt(t, {uint16_t(last + 1), uint32_t(row)}) == uri)
            ++last;
        if (spans)
            spans->push_back({row, first, last});
        return QString::fromUtf8(uri);
    }

    // A URL in the text: search the whole line, across soft wraps, so a long
    // URL that wrapped is found from any of its rows. The line is read in
    // screen rows, so the part of it scrolled out of view still counts.
    GhosttyGridRef hereRef{};
    GhosttyPointCoordinate hereScreen{};
    size_t totalRows = 0;
    if (!viewportRef(t, here, hereRef)
        || ghostty_terminal_point_from_grid_ref(t, &hereRef, GHOSTTY_POINT_TAG_SCREEN, &hereScreen) != GHOSTTY_SUCCESS
        || ghostty_terminal_get(t, GHOSTTY_TERMINAL_DATA_TOTAL_ROWS, &totalRows) != GHOSTTY_SUCCESS)
        return {};
    const int64_t screenRow = hereScreen.y;
    const int64_t viewTop = screenRow - row; // the screen row at the top of the viewport
    constexpr int kMaxWrappedRows = 16;
    // Whether the line may go on past what was read, above or below.
    bool openAbove = false, openBelow = false;
    int64_t top = screenRow, bottom = screenRow;
    while (top > 0) {
        const std::optional<bool> wraps = rowWraps(t, uint32_t(top - 1));
        if (!wraps || !*wraps) {
            openAbove = !wraps;
            break;
        }
        if (screenRow - top >= kMaxWrappedRows) {
            openAbove = true;
            break;
        }
        --top;
    }
    while (true) {
        const std::optional<bool> wraps = rowWraps(t, uint32_t(bottom));
        if (!wraps || !*wraps) {
            openBelow = !wraps;
            break;
        }
        if (bottom + 1 >= int64_t(totalRows) || bottom - screenRow >= kMaxWrappedRows) {
            openBelow = true;
            break;
        }
        ++bottom;
    }
    QString text;
    std::vector<QPoint> cellOf; // the cell each UTF-16 unit of `text` came from, in screen rows
    qsizetype at = -1;
    for (int64_t r = top; r <= bottom; ++r) {
        for (int c = 0; c < grid.cols; ++c) {
            const std::optional<QString> glyph = cellText(t, c, r);
            if (!glyph)
                return {};
            if (glyph->isEmpty()) { // a wide character's spacer
                if (r == screenRow && c == col)
                    at = text.size() - 1;
                continue;
            }
            if (r == screenRow && c == col)
                at = text.size();
            text += *glyph;
            cellOf.insert(cellOf.end(), size_t(glyph->size()), QPoint(c, int(r - viewTop)));
        }
    }
    const TextLink link = findLinkAt(text, at);
    if (!link.isValid())
        return {};
    // A link running into a line we couldn't read to its end would open cut
    // short, so it doesn't open at all. The match is checked before its
    // trailing punctuation is trimmed: a period that happens to fall at the
    // limit would hide that the URL goes on.
    if (openBelow && link.matchEnd == text.size())
        return {};
    // Read from partway into a line, the match could be the tail of a URL
    // that starts above what was read ("...?next=https://..."). It opens
    // when something no URL can hold comes before it, in what was read or a
    // little way above, and matching from there still starts it where it
    // did. Otherwise its start is too far up to tell.
    if (openAbove) {
        qsizetype i = link.start;
        while (i > 0 && !endsUrl(text.at(i - 1)))
            --i;
        if (i == 0) {
            const std::optional<QString> above = runAbove(t, top, grid.cols);
            if (!above || findLinkAt(*above + text, above->size() + at).start != above->size() + link.start)
                return {};
        }
    }
    if (spans) {
        for (qsizetype i = link.start; i < link.end; ++i) {
            const QPoint cell = cellOf[size_t(i)];
            if (cell.y() < 0 || cell.y() >= grid.rows)
                continue; // out of view
            if (spans->empty() || spans->back().row != cell.y())
                spans->push_back({cell.y(), cell.x(), cell.x()});
            else
                spans->back().last = cell.x();
        }
    }
    return link.url;
}

void TerminalItem::updateHoverLink()
{
    std::vector<LinkSpan> spans;
    const QString url = m_hovering && m_ctrlHeld && m_selectDrag == SelectDrag::None ? linkAt(m_hoverPos, &spans)
                                                                                      : QString();
    if (url == m_linkUrl && spans == m_linkSpans)
        return;
    if (url.isEmpty() != m_linkUrl.isEmpty()) {
        if (url.isEmpty())
            unsetCursor();
        else
            setCursor(Qt::PointingHandCursor);
    }
    m_linkUrl = url;
    m_linkSpans = std::move(spans);
    update();
}

void TerminalItem::focusInEvent(QFocusEvent *event)
{
    QQuickItem::focusInEvent(event);
    // Ask the compositor for the keymap now, so it's there by the first key.
    XkbKeymap::instance();
    scheduleFocusReport();
    update();
}

void TerminalItem::focusOutEvent(QFocusEvent *event)
{
    QQuickItem::focusOutEvent(event);
    leaveCopyMode();
    m_deadKey = false;
    m_preedit.clear();
    // Ctrl's release goes to whatever has focus now, so stop counting on it.
    m_ctrlHeld = false;
    updateHoverLink();
    scheduleFocusReport();
    update();
}

void TerminalItem::itemChange(ItemChange change, const ItemChangeData &data)
{
    if (change == ItemSceneChange) {
        // Another window, or none: the item keeps its active focus within a
        // window, so whether that window is active counts too.
        disconnect(m_windowActive);
        if (data.window)
            m_windowActive = connect(data.window, &QWindow::activeChanged, this, &TerminalItem::scheduleFocusReport);
        scheduleFocusReport();
        updateMetrics();
    } else if (change == ItemDevicePixelRatioHasChanged) {
        // Moved to a screen with another pixel ratio: snap the cells to its
        // pixels again.
        updateMetrics();
    }
    QQuickItem::itemChange(change, data);
}

bool TerminalItem::focusShown() const
{
    return m_core && hasActiveFocus() && window() && window()->isActive();
}

void TerminalItem::scheduleFocusReport()
{
    if (!m_focusReport.isActive())
        m_focusReport.start();
}

void TerminalItem::reportFocusOut()
{
    m_focusReport.stop();
    if (!m_focusReported)
        return;
    m_focusReported = false;
    emit focusInput(QStringLiteral(R"({"action":"out"})"));
}

void TerminalItem::reportFocus()
{
    updateCursorBlink();
    const bool focused = focusShown();
    if (focused == m_focusReported)
        return;
    m_focusReported = focused;
    emit focusInput(focused ? QStringLiteral(R"({"action":"in"})") : QStringLiteral(R"({"action":"out"})"));
}

void TerminalItem::updateCursorBlink()
{
    int interval = 530;
    bool allowBlink = true;
    if (m_cursorBlinkSpeed == QLatin1String("off")) {
        allowBlink = false;
    } else if (m_cursorBlinkSpeed == QLatin1String("slow")) {
        interval = 800;
    } else if (m_cursorBlinkSpeed == QLatin1String("fast")) {
        interval = 300;
    } else if (m_cursorBlinkSpeed == QLatin1String("custom")) {
        interval = std::clamp(m_cursorBlinkIntervalMs, 150, 2000);
    }
    if (m_cursorBlink.interval() != interval)
        m_cursorBlink.setInterval(interval);

    const bool blink = allowBlink && m_cursorBlinking && m_active && hasActiveFocus() && window() && window()->isActive();
    if (blink == m_cursorBlink.isActive())
        return;
    if (blink) {
        m_cursorBlink.start();
    } else {
        m_cursorBlink.stop();
    }
    if (!m_blinkShown) {
        m_blinkShown = true;
        update();
    }
}

void TerminalItem::resetCursorBlink()
{
    if (!m_cursorBlink.isActive())
        return;
    m_cursorBlink.start();
    if (!m_blinkShown) {
        m_blinkShown = true;
        update();
    }
}
