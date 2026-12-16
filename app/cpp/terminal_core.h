#pragma once

// libghostty-vt has a struct field named `emit`, which is a Qt macro.
#pragma push_macro("emit")
#undef emit
#include <ghostty/vt.h>
#pragma pop_macro("emit")

#include <QByteArray>
#include <QHash>
#include <QObject>
#include <QString>

#include <atomic>
#include <memory>
#include <mutex>
#include <set>

#include "rust/cxx.h"

// The local replica of one Rex terminal block. The Rex data stream is a
// Ghostty snapshot followed by VT bytes, with Rex's own messages
// (`ESC _ rex1;<nonce>;<json> ESC \`) placed where they're safe to apply.
// Bytes arrive on the network thread; the renderer reads under `mutex`.
class TerminalCore
{
public:
    static std::shared_ptr<TerminalCore> get(const QString &blockId);
    // After the last view of a block lets go: forget the core if no stream
    // ever fed it.
    static void dropIfUnused(const QString &blockId, const TerminalCore *core);
    // Like get, but never creates one, so a stream that outlives its block
    // can't bring the block back.
    static std::shared_ptr<TerminalCore> find(const QString &blockId);
    // Free the core. A later begin() below `floor` won't recreate it.
    static void drop(const QString &blockId, uint64_t floor = 0);
    // The core for a stream starting at `generation`, or null if the block
    // was released after that stream was made.
    static std::shared_ptr<TerminalCore> forStream(const QString &blockId, uint64_t generation);

    ~TerminalCore();

    // Network thread.
    // `generation` rises with each stream. `begin` ignores one older than the
    // current stream's; `feed` and `ended` ignore any but the current one.
    void begin(uint64_t generation, uint64_t nonce, const QString &connectionToken);
    void feed(uint64_t generation, const uint8_t *data, size_t len);
    void ended(uint64_t generation);

    // GUI thread. Items register to hear about new output.
    void attach(QObject *item);
    void detach(QObject *item);
    void notified() { m_notifyPending = false; }
    bool hasSnapshotFor(const QString &connectionToken, uint64_t renderedSerial) const;

    mutable std::mutex mutex;
    // Null until the first snapshot decodes. After a reconnect the old screen
    // stays here until the new stream's snapshot replaces it.
    GhosttyTerminal terminal = nullptr;
    // Rises each time `terminal` is replaced (and the old one freed), so state
    // tied to one terminal, like a selection gesture, can tell it's stale even
    // if the new terminal lands at the same address.
    uint64_t terminalSerial = 0;
    bool childExited = false;

private:
    void tryDecodeSnapshot();
    void writeVt(const char *data, size_t len);
    void vtWrite(const char *data, size_t len);
    void handleRexMessage(const QByteArray &json);
    void notify();
    void installCallbacks();
    static void onPtyWrite(GhosttyTerminal, void *, const uint8_t *, size_t);
    static void onClipboardRead(GhosttyTerminal, void *, const GhosttyClipboardRead *) {}
    static void onDesktopNotification(GhosttyTerminal, void *userdata, const GhosttyTerminalDesktopNotification *n);

    QString m_blockId;

    uint64_t m_nonce = 0;
    uint64_t m_generation = 0;
    QString m_connectionToken;
    uint64_t m_snapshotGeneration = 0; // stamped only on successful snapshot installation
    QByteArray m_nonceText;
    QByteArray m_snapshot; // bytes collected until the snapshot decodes
    bool m_awaitingSnapshot = true;
    QByteArray m_carry;    // a partial `ESC _ rex1;` message split across chunks

    mutable std::mutex m_itemsMutex;
    std::set<QObject *> m_items;
    std::atomic<bool> m_notifyPending{false};
};

// Called from Rust (the data stream tasks).
void la_terminal_begin(rust::Str blockId, uint64_t generation, uint64_t nonce, rust::Str connectionToken);
void la_terminal_feed(rust::Str blockId, uint64_t generation, rust::Slice<const uint8_t> bytes);
void la_terminal_ended(rust::Str blockId, uint64_t generation);
// The block is gone: forget its emulator. Panes still showing it keep their
// own reference until they go too.
void la_terminal_release(rust::Str blockId, uint64_t floor);
