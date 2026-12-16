#pragma once

#include <QColor>
#include <QFont>
#include <QHash>
#include <QQuickItem>
#include <QString>
#include <QTimer>

#include <memory>
#include <vector>

#include "terminal_core.h"

class QSGNode;

// Draws one Rex terminal block and turns keyboard, IME and wheel input into
// Rex events for QML to send. Rendering goes through the Qt Quick scene
// graph: background runs as rectangle nodes and text runs as QSGTextNodes
// (GPU glyph atlases), with each row cached until libghostty-vt marks it dirty.
class TerminalItem : public QQuickItem
{
    Q_OBJECT
    QML_ELEMENT

    Q_PROPERTY(QString blockId READ blockId WRITE setBlockId NOTIFY blockIdChanged)
    Q_PROPERTY(QString fontFamily READ fontFamily WRITE setFontFamily NOTIFY fontChanged)
    Q_PROPERTY(qreal fontSize READ fontSize WRITE setFontSize NOTIFY fontChanged)
    Q_PROPERTY(QString fontStyle READ fontStyle WRITE setFontStyle NOTIFY fontChanged)
    Q_PROPERTY(QString boldFace MEMBER m_boldFace NOTIFY textStyleChanged)
    Q_PROPERTY(QString italicFace MEMBER m_italicFace NOTIFY textStyleChanged)
    Q_PROPERTY(QString boldItalicFace MEMBER m_boldItalicFace NOTIFY textStyleChanged)
    Q_PROPERTY(bool boldBright MEMBER m_boldBright NOTIFY textStyleChanged)
    Q_PROPERTY(int fontWeight READ fontWeight WRITE setFontWeight NOTIFY fontChanged)
    Q_PROPERTY(int lineHeightPercent READ lineHeightPercent WRITE setLineHeightPercent NOTIFY fontChanged)
    Q_PROPERTY(qreal characterSpacing READ characterSpacing WRITE setCharacterSpacing NOTIFY fontChanged)
    Q_PROPERTY(bool allowsLigatures READ allowsLigatures WRITE setAllowsLigatures NOTIFY fontChanged)
    Q_PROPERTY(QString boldItalic READ boldItalic WRITE setBoldItalic NOTIFY fontChanged)
    Q_PROPERTY(bool fontSmoothing READ fontSmoothing WRITE setFontSmoothing NOTIFY fontChanged)
    Q_PROPERTY(bool improveTextContrast READ improveTextContrast WRITE setImproveTextContrast NOTIFY colorsChanged)
    Q_PROPERTY(bool forceThemePalette READ forceThemePalette WRITE setForceThemePalette NOTIFY colorsChanged)
    Q_PROPERTY(QString cursorStyle READ cursorStyle WRITE setCursorStyle NOTIFY colorsChanged)
    Q_PROPERTY(qreal cursorThickness MEMBER m_cursorThickness NOTIFY cursorAppearanceChanged)
    Q_PROPERTY(bool cursorRounded MEMBER m_cursorRounded NOTIFY cursorAppearanceChanged)
    Q_PROPERTY(bool cursorSmooth MEMBER m_cursorSmooth NOTIFY cursorAppearanceChanged)
    Q_PROPERTY(QString cursorBlinkSpeed READ cursorBlinkSpeed WRITE setCursorBlinkSpeed NOTIFY colorsChanged)
    Q_PROPERTY(int cursorBlinkIntervalMs READ cursorBlinkIntervalMs WRITE setCursorBlinkIntervalMs NOTIFY colorsChanged)
    Q_PROPERTY(bool cursorStyleForced READ cursorStyleForced WRITE setCursorStyleForced NOTIFY colorsChanged)
    Q_PROPERTY(bool copyOnSelect READ copyOnSelect WRITE setCopyOnSelect NOTIFY colorsChanged)
    Q_PROPERTY(bool copyMode READ copyMode NOTIFY copyModeChanged)
    Q_PROPERTY(qreal scrollPosition READ scrollPosition NOTIFY scrollbarChanged)
    Q_PROPERTY(qreal scrollSize READ scrollSize NOTIFY scrollbarChanged)
    Q_PROPERTY(QString selectionForegroundMode READ selectionForegroundMode WRITE setSelectionForegroundMode NOTIFY colorsChanged)
    Q_PROPERTY(QColor selectionForeground READ selectionForeground WRITE setSelectionForeground NOTIFY colorsChanged)
    Q_PROPERTY(bool selectionRoundedCorners READ selectionRoundedCorners WRITE setSelectionRoundedCorners NOTIFY colorsChanged)
    Q_PROPERTY(QString terminalAnchor READ terminalAnchor WRITE setTerminalAnchor NOTIFY colorsChanged)
    Q_PROPERTY(QColor background READ background WRITE setBackground NOTIFY colorsChanged)
    // The terminal's default background as the theme sets it. While the
    // program leaves it alone, `background` is drawn in its place, so the
    // pane can fade with the card around it.
    Q_PROPERTY(QColor themeBackground READ themeBackground WRITE setThemeBackground NOTIFY colorsChanged)
    // Our theme's 16 ANSI colors. A terminal another client owns carries
    // that client's palette; while we draw it on our card, ANSI colors the
    // program didn't redefine come from here instead.
    Q_PROPERTY(QVariantList ansiPalette READ ansiPalette WRITE setAnsiPalette NOTIFY colorsChanged)
    Q_PROPERTY(QColor foreground READ foreground WRITE setForeground NOTIFY colorsChanged)
    Q_PROPERTY(QColor cursorColor READ cursorColor WRITE setCursorColor NOTIFY colorsChanged)
    // The background of selected cells. Text keeps its own color unless it
    // would be hard to read on this.
    Q_PROPERTY(QColor selectionColor READ selectionColor WRITE setSelectionColor NOTIFY colorsChanged)
    Q_PROPERTY(bool active READ active WRITE setActive NOTIFY activeChanged)
    Q_PROPERTY(bool interceptKeys MEMBER m_interceptKeys NOTIFY interceptKeysChanged)
    Q_PROPERTY(int columns READ columns NOTIFY gridChanged)
    Q_PROPERTY(int rows READ rows NOTIFY gridChanged)
    Q_PROPERTY(qreal cellWidth READ cellWidth NOTIFY gridChanged)
    Q_PROPERTY(qreal cellHeight READ cellHeight NOTIFY gridChanged)
    Q_PROPERTY(bool alternateScreen READ alternateScreen NOTIFY alternateScreenChanged)

public:
    explicit TerminalItem(QQuickItem *parent = nullptr);
    ~TerminalItem() override;

    QString blockId() const { return m_blockId; }
    void setBlockId(const QString &id);
    // Image paste: compare the pinned Workspace.hostConnection, not the clipboard request token.
    Q_INVOKABLE bool displaysConnection(const QString &token) const;
    QString fontFamily() const { return m_font.family(); }
    void setFontFamily(const QString &family);
    qreal fontSize() const { return m_font.pixelSize(); }
    void setFontSize(qreal size);
    QString fontStyle() const { return m_fontStyle; }
    void setFontStyle(const QString &style);
    int fontWeight() const { return m_fontWeight; }
    void setFontWeight(int weight);
    int lineHeightPercent() const { return m_lineHeightPercent; }
    void setLineHeightPercent(int pct);
    qreal characterSpacing() const { return m_characterSpacing; }
    void setCharacterSpacing(qreal px);
    bool allowsLigatures() const { return m_allowsLigatures; }
    void setAllowsLigatures(bool allow);
    QString boldItalic() const { return m_boldItalic; }
    void setBoldItalic(const QString &mode);
    bool fontSmoothing() const { return m_fontSmoothing; }
    void setFontSmoothing(bool smooth);
    bool improveTextContrast() const { return m_improveTextContrast; }
    void setImproveTextContrast(bool improve);
    bool forceThemePalette() const { return m_forceThemePalette; }
    void setForceThemePalette(bool force);
    QString cursorStyle() const { return m_cursorStyle; }
    void setCursorStyle(const QString &style);
    QString cursorBlinkSpeed() const { return m_cursorBlinkSpeed; }
    void setCursorBlinkSpeed(const QString &speed);
    int cursorBlinkIntervalMs() const { return m_cursorBlinkIntervalMs; }
    void setCursorBlinkIntervalMs(int ms);
    bool cursorStyleForced() const { return m_cursorStyleForced; }
    void setCursorStyleForced(bool forced);
    bool copyOnSelect() const { return m_copyOnSelect; }
    void setCopyOnSelect(bool copy);
    QString selectionForegroundMode() const { return m_selectionForegroundMode; }
    void setSelectionForegroundMode(const QString &mode);
    QColor selectionForeground() const { return m_selectionForeground; }
    void setSelectionForeground(const QColor &c);
    bool selectionRoundedCorners() const { return m_selectionRoundedCorners; }
    void setSelectionRoundedCorners(bool rounded);
    QString terminalAnchor() const { return m_terminalAnchor; }
    void setTerminalAnchor(const QString &anchor);
    QColor background() const { return m_background; }
    void setBackground(const QColor &c);
    QColor themeBackground() const { return m_themeBackground; }
    QVariantList ansiPalette() const { return m_paletteList; }
    void setAnsiPalette(const QVariantList &list);
    void setThemeBackground(const QColor &c);
    QColor foreground() const { return m_foreground; }
    void setForeground(const QColor &c);
    QColor cursorColor() const { return m_cursorColor; }
    void setCursorColor(const QColor &c);
    QColor selectionColor() const { return m_selectionColor; }
    void setSelectionColor(const QColor &c);
    bool active() const { return m_active; }
    void setActive(bool active);
    int columns() const { return m_columns; }
    int rows() const { return m_rows; }
    qreal cellWidth() const { return m_cellWidth; }
    qreal cellHeight() const { return m_cellHeight; }
    bool alternateScreen() const { return m_alternateScreen; }
    bool copyMode() const { return bool(m_copy); }
    qreal scrollPosition() const { return m_scrollPosition; }
    qreal scrollSize() const { return m_scrollSize; }

    Q_INVOKABLE bool enterCopyMode();
    Q_INVOKABLE void scrollToPosition(qreal position);
    Q_INVOKABLE void scrollToBottom();
    Q_INVOKABLE void scrollToTop();
    Q_INVOKABLE void scrollLines(qreal lines);
    Q_INVOKABLE void scrollPages(qreal pages);
    // Input that didn't come through a key event (a paste from the menu or
    // a shortcut): back to the live view, and the cursor solid, as typing.
    Q_INVOKABLE void userInput();
    Q_INVOKABLE QString clipboardText() const;
    // The primary selection (what was last selected anywhere), for
    // Shift+Insert and middle click; empty where there's none.
    Q_INVOKABLE QString primaryText() const;
    Q_INVOKABLE void copyText(const QString &text) const;
    // Whether the terminal has selected text. The selection belongs to the
    // terminal, so every view of a block shares it.
    Q_INVOKABLE bool hasSelection() const;
    // Whether the program asked for bracketed paste (mode 2004).
    Q_INVOKABLE bool bracketedPaste() const;
    // Drop `key`'s auto-repeats in every terminal until it's released (the
    // Enter that approved a paste, still held).
    // `scan`: its native scan code, which matches the key's repeats however
    // the layout reports them (Alt+Shift+1 as "1" or "!").
    Q_INVOKABLE void swallowHeldKey(int key, int scan = 0) { s_swallowedKey = key; s_swallowedScan = scan; }
    // From a handler of interceptedKey: that key is for the program after
    // all (the leader's chord pressed twice), and is typed as usual.
    Q_INVOKABLE void passInterceptedKey() { m_passIntercepted = true; }
    static bool isSwallowed(const QKeyEvent *event)
    {
        if (s_swallowedScan != 0) return int(event->nativeScanCode()) == s_swallowedScan;
        return s_swallowedKey != 0 && event->key() == s_swallowedKey;
    }
    static void clearSwallowed() { s_swallowedKey = 0; s_swallowedScan = 0; }
    // A cell in device pixels on the window's own screen, as Rex wants it.
    Q_INVOKABLE int deviceCellWidth() const;
    Q_INVOKABLE int deviceCellHeight() const;
    Q_INVOKABLE void clearSelection();
    // Copy the selected text to the clipboard. False if nothing's selected.
    Q_INVOKABLE bool copySelection();
    // The same for any block, by id, for a shortcut that isn't in the pane.
    Q_INVOKABLE bool copyBlockSelection(const QString &blockId) const;
    // Release the buttons a program saw pressed, as mouseInput. For a pane
    // that's going away with a button held, whose release won't come here:
    // call it while the block can still take input.
    Q_INVOKABLE void releaseForwardedButtons();
    // Tell the program the terminal lost focus, if it last heard it had
    // it, as focusInput. For a pane that's going away with focus.
    Q_INVOKABLE void reportFocusOut();

signals:
    // Any press in the terminal, whether or not a program tracks the mouse.
    void pressed();
    void blockIdChanged();
    void fontChanged();
    void textStyleChanged();
    void cursorAppearanceChanged();
    void colorsChanged();
    void activeChanged();
    void interceptKeysChanged();
    void gridChanged();
    void alternateScreenChanged();
    void copyModeChanged();
    void scrollbarChanged();
    // A key for `client.key`, as the JSON `key` object Rex expects.
    void keyInput(const QString &keyJson);
    // Text to type as-is: an input method's commit.
    void textInput(const QString &text);
    // Bytes for this pane itself, not typing (the wheel's cursor keys in
    // the alternate screen): they go to this pane even when it isn't the
    // focused one.
    void paneText(const QString &text);
    // A key pressed while interceptKeys is on (the leader is waiting).
    void interceptedKey(const QString &text, int key, int modifiers);
    // A wheel event for `block.event` while a program is tracking the mouse.
    void wheelInput(const QString &payloadJson);
    // The wheel moved this terminal (scrollback, a program, alternate
    // scroll): the user is using it.
    void scrolled();
    void sideSwipe(bool right, bool alt);
    // A mouse press, release or motion for `block.event` (type "mouse")
    // while a program is tracking the mouse. Shift bypasses it.
    void mouseInput(const QString &payloadJson);
    // The terminal gained or lost keyboard focus, as the program would see
    // it: the item's active focus in an active window. For `block.event`
    // (type "focus"), which reports it to a program that asked (mode 1004).
    void focusInput(const QString &payloadJson);
    // A right click, for the pane's context menu (item coordinates).
    void contextMenuRequested(qreal x, qreal y);
    // A middle click: paste this (the primary selection) into the terminal.
    void pasteRequested(const QString &text);
    // Ctrl+click on a link: an OSC 8 hyperlink, or a URL in the text.
    void linkActivated(const QString &url);
    // Fired after text is copied to the clipboard from this pane.
    void copied();

public slots:
    void onOutput();

protected:
    QSGNode *updatePaintNode(QSGNode *old, UpdatePaintNodeData *) override;
    void geometryChange(const QRectF &newGeometry, const QRectF &oldGeometry) override;
    void keyPressEvent(QKeyEvent *event) override;
    void keyReleaseEvent(QKeyEvent *event) override;
    void inputMethodEvent(QInputMethodEvent *event) override;
    QVariant inputMethodQuery(Qt::InputMethodQuery query) const override;
    void wheelEvent(QWheelEvent *event) override;
    void mousePressEvent(QMouseEvent *event) override;
    void mouseReleaseEvent(QMouseEvent *event) override;
    void mouseMoveEvent(QMouseEvent *event) override;
    void mouseUngrabEvent() override;
    void hoverEnterEvent(QHoverEvent *event) override;
    void hoverMoveEvent(QHoverEvent *event) override;
    void hoverLeaveEvent(QHoverEvent *event) override;
    void focusInEvent(QFocusEvent *event) override;
    void focusOutEvent(QFocusEvent *event) override;
    void itemChange(ItemChange change, const ItemChangeData &data) override;

private:
    // Focus reports. Changes settle on the next turn of the event loop, so
    // focus passing through on its way back (a window's focus out and its
    // deactivation, a modal handing focus straight back) sends one report
    // or none.
    void scheduleFocusReport();
    void reportFocus();
    // Start or stop the cursor's blink: only a focused pane whose program
    // asked for a blinking cursor blinks.
    void updateCursorBlink();
    // Show the cursor and start its blink over, as Ghostty does on input.
    void resetCursorBlink();
    bool focusShown() const;
    qreal preeditX() const;
    QRectF imCursorRect() const;
    void updateMetrics();
    void updateGrid();
    void scrollViewport(GhosttyTerminalScrollViewportTag tag, int lines = 0);
    void copyModeKey(int key, Qt::KeyboardModifiers mods, int wheelRows = 0);
    void leaveCopyMode(bool yank = false);
    void releaseCore();
    // The mouse tracking mode a program turned on: 0 (none), 9 (X10),
    // 1000 (normal), 1002 (button motion) or 1003 (any motion).
    int mouseMode() const;
    // Whether the program asked for SGR-pixels reports (mode 1016).
    bool mousePixels() const;
    // A point in item coordinates as the device pixel Rex reports.
    QPoint devicePixel(QPointF pos) const;
    // Whether motion to `pos` is news to the program: another cell, or in
    // SGR-pixels mode another pixel.
    bool mouseMoved(QPointF pos) const;
    void sendMouse(const char *action, Qt::MouseButton button, Qt::MouseButtons held, QPointF pos,
                   Qt::KeyboardModifiers mods);

    // Selection, through libghostty's gesture API so clicks, drags, double
    // and triple clicks behave as in Ghostty. Each call takes core->mutex.
    enum class SelectDrag { None, Gesture, Extend };
    void selectPress(QPointF pos, bool extend);
    void selectDrag(QPointF pos);
    void selectRelease(QPointF pos, bool inside);
    void selectAutoscroll();
    // Free the gesture, against the terminal it was used with if that's
    // still alive. Call with core->mutex held.
    void dropGestureLocked();
    // The gesture for the current terminal, made fresh if the terminal was
    // replaced. Call with core->mutex held and a terminal present.
    GhosttySelectionGesture gestureLocked();

    // Links. A span is one row's part of a link, in viewport cells.
    struct LinkSpan {
        int row, first, last;
        bool operator==(const LinkSpan &o) const { return row == o.row && first == o.first && last == o.last; }
    };
    // The link at `pos` (item coordinates), and the cells it covers.
    QString linkAt(QPointF pos, std::vector<LinkSpan> *spans) const;
    // Underline the link under the pointer while Ctrl is held.
    void updateHoverLink();

    QString m_blockId;
    std::shared_ptr<TerminalCore> m_core;
    struct CopyMode;
    std::unique_ptr<CopyMode> m_copy;
    uint64_t m_renderedSerial = 0; // terminalSerial last synced into this item's scene graph
    GhosttyRenderState m_renderState = nullptr;
    GhosttyRenderStateRowIterator m_rowIterator = nullptr;
    GhosttyRenderStateRowCells m_rowCells = nullptr;

    QFont m_font;
    QString m_fontStyle;
    QString m_boldFace, m_italicFace, m_boldItalicFace;
    bool m_boldBright = false;
    int m_fontWeight = 400;
    int m_lineHeightPercent = 0;
    qreal m_characterSpacing = 0;
    bool m_allowsLigatures = true;
    QString m_boldItalic = QStringLiteral("both");
    bool m_fontSmoothing = true;
    bool m_improveTextContrast = true;
    bool m_forceThemePalette = false;
    QString m_cursorStyle = QStringLiteral("block");
    qreal m_cursorThickness = 2;
    bool m_cursorRounded = false;
    bool m_cursorSmooth = false;
    QString m_cursorBlinkSpeed = QStringLiteral("normal");
    int m_cursorBlinkIntervalMs = 530;
    bool m_cursorStyleForced = false;
    bool m_copyOnSelect = false;
    QString m_selectionForegroundMode = QStringLiteral("theme");
    QColor m_selectionForeground;
    bool m_selectionRoundedCorners = true;
    QString m_terminalAnchor = QStringLiteral("top");
    qreal m_anchorOffset = 0;
    QColor m_background{0x1a, 0x1b, 0x26};
    QColor m_themeBackground;
    QVariantList m_paletteList;
    std::vector<QColor> m_palette;
    QColor m_foreground{0xa9, 0xb1, 0xd6};
    QColor m_cursorColor{0xc0, 0xca, 0xf5};
    QColor m_selectionColor{0x2b, 0x3a, 0x55};
    bool m_active = false;
    bool m_interceptKeys = false;
    bool m_passIntercepted = false;
    bool m_rebuildAll = true;
    qreal m_cellWidth = 8;
    qreal m_cellHeight = 16;
    qreal m_ascent = 12;
    int m_columns = 0;
    qreal m_scrollPosition = 0;
    qreal m_scrollSize = 1;
    int m_rows = 0;
    QPointF m_cursorPos;
    QString m_preedit;
    bool m_deadKey = false;
    // The cursor rectangle the input method was last told about.
    QRectF m_imCursorRect;
    // Wheel lines and columns not yet a whole one.
    qreal m_wheelAccum = 0;
    qreal m_wheelAccumX = 0;
    qreal m_swipeDistance = 0;
    bool m_swiped = false;
    // Buttons whose press went to the program, so their release does too.
    Qt::MouseButtons m_reportedButtons;
    QPoint m_lastMouseCell{-1, -1};
    QPoint m_lastMousePixel{-1, -1}; // in device pixels, for SGR-pixels (1016) motion
    QPointF m_lastMousePos; // where the program last heard the pointer was
    // Whether the program last heard it had focus.
    bool m_focusReported = false;
    QTimer m_focusReport;
    // Whether the program asked for a blinking cursor, as last drawn, and
    // whether the blink is in its shown half.
    bool m_cursorBlinking = false;
    bool m_alternateScreen = false;
    bool m_blinkShown = true;
    QTimer m_cursorBlink;
    QMetaObject::Connection m_windowActive;

    GhosttySelectionGesture m_gesture = nullptr;
    uint64_t m_gestureSerial = 0; // core->terminalSerial the gesture belongs to
    GhosttySelectionGestureEvent m_pressEvent = nullptr;
    GhosttySelectionGestureEvent m_dragEvent = nullptr;
    GhosttySelectionGestureEvent m_releaseEvent = nullptr;
    GhosttySelectionGestureEvent m_tickEvent = nullptr;
    SelectDrag m_selectDrag = SelectDrag::None;
    QPointF m_selectPos;
    // Ticks while a drag holds the pointer above or below the terminal.
    QTimer m_autoscroll;

    bool m_hovering = false;
    bool m_ctrlHeld = false;
    // Each scancode's character with no modifiers, as the layout typed it,
    // for when there's no keymap to ask (XCB, offscreen).
    QHash<quint32, char32_t> m_levelZero;
    QPointF m_hoverPos;
    QString m_linkUrl;
    std::vector<LinkSpan> m_linkSpans;
public:
    // The key the leader consumed, whose auto-repeats no terminal types
    // until it's released (0 for none).
    static int s_swallowedKey;
    static int s_swallowedScan;
};
