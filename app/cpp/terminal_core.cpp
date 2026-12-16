#include "terminal_core.h"
#include "notifier.h"

#include <QJsonArray>
#include <QJsonDocument>
#include <QJsonObject>
#include <QMetaObject>
#include <QtGlobal>

#include <chrono>
#include <cstring>

namespace {

std::mutex g_registryMutex;
QHash<QString, std::shared_ptr<TerminalCore>> g_registry;
// Released blocks: the stream generation at release. Older streams still
// starting up mustn't recreate them.
struct Floor {
    uint64_t generation;
    std::chrono::steady_clock::time_point at; // monotonic, so clock changes can't age it
};
QHash<QString, Floor> g_floors;
// A stream starts (data.connect, then the socket) within two call
// timeouts, about 40s; after that no older stream can still begin.
constexpr auto kFloorLifetime = std::chrono::minutes(2);

const QByteArray kApcStart = QByteArrayLiteral("\x1b_rex1;");
const QByteArray kSt = QByteArrayLiteral("\x1b\\");

QString toQString(rust::Str s)
{
    return QString::fromUtf8(s.data(), static_cast<qsizetype>(s.size()));
}

bool parseHex(const QString &text, GhosttyColorRgb &out)
{
    QString hex = text.startsWith(u'#') ? text.mid(1) : text;
    if (hex.size() != 6)
        return false;
    bool ok = false;
    const uint value = hex.toUInt(&ok, 16);
    if (!ok)
        return false;
    out = {uint8_t((value >> 16) & 0xff), uint8_t((value >> 8) & 0xff), uint8_t(value & 0xff)};
    return true;
}

// How many bytes of `data`'s tail could be the start of `pattern`.
qsizetype partialSuffix(const QByteArray &data, const QByteArray &pattern)
{
    const qsizetype max = std::min(data.size(), pattern.size() - 1);
    for (qsizetype n = max; n > 0; --n) {
        if (std::memcmp(data.constData() + data.size() - n, pattern.constData(), n) == 0)
            return n;
    }
    return 0;
}

} // namespace

std::shared_ptr<TerminalCore> TerminalCore::get(const QString &blockId)
{
    std::lock_guard lock(g_registryMutex);
    auto &core = g_registry[blockId];
    if (!core) {
        core = std::make_shared<TerminalCore>();
        core->m_blockId = blockId;
    }
    return core;
}

void TerminalCore::dropIfUnused(const QString &blockId, const TerminalCore *core)
{
    std::lock_guard lock(g_registryMutex);
    auto it = g_registry.find(blockId);
    if (it == g_registry.end() || it->get() != core)
        return;
    {
        std::lock_guard items(core->m_itemsMutex);
        if (!core->m_items.empty())
            return;
    }
    std::lock_guard state(core->mutex);
    // Never fed by a stream: a placeholder a view made for a block that was
    // already released. Nothing else will free it.
    if (core->m_generation == 0)
        g_registry.erase(it);
}

std::shared_ptr<TerminalCore> TerminalCore::find(const QString &blockId)
{
    std::lock_guard lock(g_registryMutex);
    return g_registry.value(blockId);
}

void TerminalCore::drop(const QString &blockId, uint64_t floor)
{
    std::lock_guard lock(g_registryMutex);
    g_registry.remove(blockId);
    const auto now = std::chrono::steady_clock::now();
    for (auto it = g_floors.begin(); it != g_floors.end();)
        it = now - it->at > kFloorLifetime ? g_floors.erase(it) : std::next(it);
    if (floor)
        g_floors[blockId] = {floor, now};
}

std::shared_ptr<TerminalCore> TerminalCore::forStream(const QString &blockId, uint64_t generation)
{
    std::lock_guard lock(g_registryMutex);
    if (auto floor = g_floors.find(blockId); floor != g_floors.end()) {
        if (generation < floor->generation)
            return nullptr;
        g_floors.erase(floor);
    }
    auto &core = g_registry[blockId];
    if (!core) {
        core = std::make_shared<TerminalCore>();
        core->m_blockId = blockId;
    }
    // Claim the generation now, under the registry lock, so the last view
    // letting go between here and begin() can't take this core for unused.
    {
        std::lock_guard state(core->mutex);
        if (generation > core->m_generation)
            core->m_generation = generation;
    }
    return core;
}

TerminalCore::~TerminalCore()
{
    if (terminal)
        ghostty_terminal_free(terminal);
}

bool TerminalCore::hasSnapshotFor(const QString &connectionToken, uint64_t renderedSerial) const
{
    {
        std::lock_guard lock(mutex);
        if (!terminal || childExited || terminalSerial != renderedSerial
            || !m_snapshotGeneration || m_snapshotGeneration != m_generation
            || connectionToken.isEmpty() || m_connectionToken != connectionToken)
            return false;
    }
    // A view can retain a released core; don't take the registry lock under its mutex.
    return find(m_blockId).get() == this;
}

void TerminalCore::begin(uint64_t generation, uint64_t nonce, const QString &connectionToken)
{
    std::lock_guard lock(mutex);
    if (generation < m_generation)
        return;
    m_generation = generation;
    m_connectionToken = connectionToken;
    m_snapshotGeneration = 0;
    // Keep showing the current screen until the new snapshot decodes, so a
    // reconnect doesn't flash an empty pane.
    m_awaitingSnapshot = true;
    m_nonce = nonce;
    m_nonceText = QByteArray::number(static_cast<qulonglong>(nonce));
    m_snapshot.clear();
    m_carry.clear();
    childExited = false;
}

void TerminalCore::feed(uint64_t generation, const uint8_t *data, size_t len)
{
    {
        std::lock_guard lock(mutex);
        if (generation != m_generation)
            return;
        if (m_awaitingSnapshot) {
            m_snapshot.append(reinterpret_cast<const char *>(data), static_cast<qsizetype>(len));
            tryDecodeSnapshot();
        } else {
            writeVt(reinterpret_cast<const char *>(data), len);
        }
    }
    notify();
}

void TerminalCore::ended(uint64_t generation)
{
    {
        std::lock_guard lock(mutex);
        if (generation != m_generation)
            return;
        childExited = true;
    }
    notify();
}

// Walk the snapshot's record framing and only try a full decode once a
// complete empty record (READY or FINISH) has arrived, so a large
// scrollback isn't re-parsed for every 64 KiB chunk.
void TerminalCore::tryDecodeSnapshot()
{
    const auto *bytes = reinterpret_cast<const uint8_t *>(m_snapshot.constData());
    const size_t size = static_cast<size_t>(m_snapshot.size());
    if (size < 10)
        return;
    if (std::memcmp(bytes, "GHOSTSNP", 8) != 0) {
        // Not a snapshot: treat everything as VT output on a default screen.
        if (terminal)
            ghostty_terminal_free(terminal);
        ghostty_terminal_new(nullptr, &terminal, 80, 24);
        ++terminalSerial;
        m_awaitingSnapshot = false;
        QByteArray pending = std::move(m_snapshot);
        writeVt(pending.constData(), static_cast<size_t>(pending.size()));
        installCallbacks();
        return;
    }

    size_t offset = 10;
    bool sawEmptyRecord = false;
    while (offset + 10 <= size) {
        uint32_t payload = 0;
        std::memcpy(&payload, bytes + offset + 2, 4);
        if (offset + 10 + payload > size)
            break;
        if (payload == 0)
            sawEmptyRecord = true;
        offset += 10 + payload;
    }
    if (!sawEmptyRecord)
        return;

    GhosttySnapshotDecoder decoder = nullptr;
    if (ghostty_snapshot_decoder_new_buf(nullptr, &decoder, bytes, size) != GHOSTTY_SUCCESS)
        return;
    GhosttyTerminal decoded = nullptr;
    const GhosttyResult result = ghostty_snapshot_decoder_decode(decoder, &decoded);
    size_t consumed = 0;
    if (result == GHOSTTY_SUCCESS)
        ghostty_snapshot_decoder_get(decoder, GHOSTTY_SNAPSHOT_DECODER_DATA_SOURCE_OFFSET, &consumed);
    ghostty_snapshot_decoder_free(decoder);
    if (result != GHOSTTY_SUCCESS)
        return; // Probably not complete yet; wait for FINISH.

    if (terminal)
        ghostty_terminal_free(terminal);
    terminal = decoded;
    m_snapshotGeneration = m_generation;
    ++terminalSerial;
    m_awaitingSnapshot = false;
    installCallbacks();
    QByteArray rest = m_snapshot.mid(static_cast<qsizetype>(consumed));
    m_snapshot.clear();
    if (!rest.isEmpty())
        writeVt(rest.constData(), static_cast<size_t>(rest.size()));
}

// Effects the terminal reports while output plays. They're installed once
// the replayed screen is in place, so an old notification in the history
// doesn't fire again on every reconnect.
void TerminalCore::installCallbacks()
{
    // Kitty graphics need image storage. A snapshot carries its terminal's
    // limit; if that's none, use the library's default so images still draw.
    uint64_t imageLimit = 0;
    if (ghostty_terminal_get(terminal, GHOSTTY_TERMINAL_DATA_KITTY_IMAGE_STORAGE_LIMIT, &imageLimit) == GHOSTTY_SUCCESS
        && imageLimit == 0)
        ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_KITTY_IMAGE_STORAGE_LIMIT, nullptr);
    ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_USERDATA, this);
    ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_CLIPBOARD_READ,
                         reinterpret_cast<const void *>(&TerminalCore::onClipboardRead));
    ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_WRITE_PTY,
                         reinterpret_cast<const void *>(&TerminalCore::onPtyWrite));
    ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_DESKTOP_NOTIFICATION,
                         reinterpret_cast<const void *>(&TerminalCore::onDesktopNotification));
}

// Ghostty calls its read handler synchronously under the decoder lock.
// Leaving it unanswered makes Ghostty emit an empty reply. Intercept only
// that exact OSC 52 envelope, preserving BEL vs ST. All other PTY writes
// (including device responses) remain Rex's responsibility.
void TerminalCore::onPtyWrite(GhosttyTerminal, void *userdata, const uint8_t *bytes, size_t len)
{
    auto *core = static_cast<TerminalCore *>(userdata);
    const QByteArrayView data(reinterpret_cast<const char *>(bytes), qsizetype(len));
    if (core && (data == "\x1b]52;c;\a" || data == "\x1b]52;c;\x1b\\"))
        Notifier::clipboardRequest(core->m_blockId, core->m_connectionToken, data.endsWith('\a'));
}

void TerminalCore::onDesktopNotification(GhosttyTerminal, void *userdata, const GhosttyTerminalDesktopNotification *n)
{
    auto *core = static_cast<TerminalCore *>(userdata);
    if (!core || !n)
        return;
    auto str = [](const GhosttyString &s) {
        return QString::fromUtf8(reinterpret_cast<const char *>(s.ptr), static_cast<qsizetype>(s.len));
    };
    Notifier::terminalNotification(core->m_blockId, str(n->title), str(n->body));
}

// Split VT bytes around Rex messages so each one applies at its place in
// the stream. A message whose nonce doesn't match was printed by a program,
// so it goes to the terminal like any other output.
void TerminalCore::writeVt(const char *data, size_t len)
{
    QByteArray buf = m_carry;
    buf.append(data, static_cast<qsizetype>(len));
    m_carry.clear();

    qsizetype pos = 0;
    while (pos < buf.size()) {
        const qsizetype start = buf.indexOf(kApcStart, pos);
        if (start < 0) {
            const qsizetype keep = partialSuffix(buf.mid(pos), kApcStart);
            const qsizetype end = buf.size() - keep;
            if (end > pos)
                vtWrite(buf.constData() + pos, static_cast<size_t>(end - pos));
            m_carry = buf.mid(end);
            return;
        }
        if (start > pos)
            vtWrite(buf.constData() + pos, static_cast<size_t>(start - pos));

        const qsizetype end = buf.indexOf(kSt, start + kApcStart.size());
        if (end < 0) {
            m_carry = buf.mid(start);
            return;
        }
        const QByteArray body = buf.mid(start + kApcStart.size(), end - start - kApcStart.size());
        const qsizetype semi = body.indexOf(';');
        if (semi > 0 && body.left(semi) == m_nonceText) {
            handleRexMessage(body.mid(semi + 1));
        } else {
            vtWrite(buf.constData() + start, static_cast<size_t>(end + kSt.size() - start));
        }
        pos = end + kSt.size();
    }
}

// A selection whose row the output scrolls or erases away is cleared by
// libghostty-vt itself; scripts/patches has the fix for 1.0.2.
void TerminalCore::vtWrite(const char *data, size_t len)
{
    ghostty_terminal_vt_write(terminal, reinterpret_cast<const uint8_t *>(data), len);
}

void TerminalCore::handleRexMessage(const QByteArray &json)
{
    static const bool debug = qEnvironmentVariableIsSet("LITTLE_ARMS_DEBUG");
    if (debug)
        qInfo("rex message: %s", json.constData());
    const QJsonObject msg = QJsonDocument::fromJson(json).object();
    const QString type = msg.value(u"type").toString();
    if (type == u"resize") {
        const int cols = msg.value(u"cols").toInt();
        const int rows = msg.value(u"rows").toInt();
        if (cols > 0 && rows > 0) {
            ghostty_terminal_resize(terminal, static_cast<uint16_t>(cols), static_cast<uint16_t>(rows),
                                    static_cast<uint32_t>(msg.value(u"cell_width_px").toInt()),
                                    static_cast<uint32_t>(msg.value(u"cell_height_px").toInt()));
        }
    } else if (type == u"theme") {
        GhosttyColorRgb rgb;
        if (parseHex(msg.value(u"foreground").toString(), rgb))
            ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_COLOR_FOREGROUND, &rgb);
        if (parseHex(msg.value(u"background").toString(), rgb))
            ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_COLOR_BACKGROUND, &rgb);
        if (parseHex(msg.value(u"cursor").toString(), rgb))
            ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_COLOR_CURSOR, &rgb);
        const QJsonArray palette = msg.value(u"palette").toArray();
        if (!palette.isEmpty()) {
            // Start from the default palette (not the effective one, which
            // holds a program's OSC 4 changes) and overlay the theme's, so a
            // program's later reset still goes back to the theme's color.
            GhosttyColorRgb colors[256] = {};
            ghostty_terminal_get(terminal, GHOSTTY_TERMINAL_DATA_COLOR_PALETTE_DEFAULT, colors);
            for (const auto &entry : palette) {
                const QStringList parts = entry.toString().split(u'=');
                bool ok = false;
                const int index = parts.value(0).toInt(&ok);
                if (ok && index >= 0 && index < 256 && parts.size() == 2)
                    parseHex(parts[1], colors[index]);
            }
            ghostty_terminal_set(terminal, GHOSTTY_TERMINAL_OPT_COLOR_PALETTE, &colors);
        }
    } else if (type == u"child_exited") {
        childExited = true;
    }
}

// A repaint queued for an item that's going away is dropped with it, and
// one queued before an item arrives never reaches it; either way the next
// output must queue afresh, so both clear the pending flag.
void TerminalCore::attach(QObject *item)
{
    std::lock_guard lock(m_itemsMutex);
    m_items.insert(item);
    m_notifyPending = false;
}

void TerminalCore::detach(QObject *item)
{
    std::lock_guard lock(m_itemsMutex);
    m_items.erase(item);
    m_notifyPending = false;
}

// Coalesce: one queued repaint per batch of output, however many chunks.
void TerminalCore::notify()
{
    if (m_notifyPending.exchange(true))
        return;
    std::lock_guard lock(m_itemsMutex);
    for (QObject *item : m_items)
        QMetaObject::invokeMethod(item, "onOutput", Qt::QueuedConnection);
    if (m_items.empty())
        m_notifyPending = false;
}

void la_terminal_begin(rust::Str blockId, uint64_t generation, uint64_t nonce, rust::Str connectionToken)
{
    if (auto core = TerminalCore::forStream(toQString(blockId), generation))
        core->begin(generation, nonce, toQString(connectionToken));
}

void la_terminal_feed(rust::Str blockId, uint64_t generation, rust::Slice<const uint8_t> bytes)
{
    if (auto core = TerminalCore::find(toQString(blockId)))
        core->feed(generation, bytes.data(), bytes.size());
}

void la_terminal_ended(rust::Str blockId, uint64_t generation)
{
    if (auto core = TerminalCore::find(toQString(blockId)))
        core->ended(generation);
}

void la_terminal_release(rust::Str blockId, uint64_t floor)
{
    TerminalCore::drop(toQString(blockId), floor);
}
