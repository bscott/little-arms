#include "notifier.h"

#include <QCoreApplication>
#include <QFile>
#include <QFontDatabase>
#include <QMetaObject>
#include <QProcess>
#include <QQmlEngine>
#include <QStandardPaths>
#include <QTimer>

#include <algorithm>
#include <cmath>
#include <mutex>

namespace {
// Terminal callbacks on the network thread post to the notifier. The mutex
// spans the post and the destructor's reset, so a post never reaches a
// notifier that's being destroyed (Qt drops events still queued for it).
std::mutex g_mutex;
Notifier *g_notifier = nullptr;
}

Notifier::Notifier(QObject *parent) : QObject(parent)
{
    // However QML makes the singleton, terminals reach this one.
    std::lock_guard lock(g_mutex);
    if (!g_notifier)
        g_notifier = this;
}

Notifier::~Notifier()
{
    {
        std::lock_guard lock(g_mutex);
        if (g_notifier == this)
            g_notifier = nullptr;
    }
    // Stop waiting on notifications still up; they stay on screen.
    for (QProcess *proc : findChildren<QProcess *>()) {
        proc->disconnect(this);
        proc->kill();
        proc->waitForFinished(100);
    }
}

Notifier *Notifier::instance()
{
    {
        std::lock_guard lock(g_mutex);
        if (g_notifier)
            return g_notifier;
    }
    return new Notifier(QCoreApplication::instance());
}

Notifier *Notifier::create(QQmlEngine *, QJSEngine *)
{
    Notifier *n = instance();
    QQmlEngine::setObjectOwnership(n, QQmlEngine::CppOwnership);
    return n;
}

bool Notifier::available() const
{
    static const bool found = !QStandardPaths::findExecutable(QStringLiteral("notify-send")).isEmpty();
    return found;
}

void Notifier::send(const QString &title, const QString &body, const QString &sessionId, const QString &windowId)
{
    constexpr int kMaxWaiting = 6;
    const QString key = sessionId + QLatin1Char('/') + windowId;

    // Replace this tab's notification instead of stacking another, and stop
    // waiting on the old one. Until the old one's id is known there's
    // nothing to replace yet, so the newest waits for it.
    QString replaceId;
    if (auto it = m_pending.find(key); it != m_pending.end() && it->id.isEmpty()) {
        const bool first = !it->next;
        it->next = Next{title, body, sessionId, windowId};
        // A notify-send that never prints its id mustn't hold the tab's
        // notifications forever: after a few seconds, show the newest anyway.
        if (first) {
            QTimer::singleShot(3000, this, [this, key, proc = it->proc] {
                auto it = m_pending.find(key);
                if (it == m_pending.end() || it->proc != proc || !it->id.isEmpty() || !it->next)
                    return;
                const Next next = *it->next;
                // A helper that hasn't printed an id by now is stuck; stop it
                // so stuck ones can't pile up.
                stopHelper(it->proc);
                m_pending.erase(it);
                m_order.removeAll(key);
                send(next.title, next.body, next.sessionId, next.windowId);
            });
        }
        return;
    }
    if (auto it = m_pending.find(key); it != m_pending.end()) {
        replaceId = it->id;
        stopHelper(it->proc);
        m_pending.erase(it);
        m_order.removeAll(key);
    }
    while (m_order.size() >= kMaxWaiting) {
        const QString oldest = m_order.takeFirst();
        stopHelper(m_pending.take(oldest).proc);
    }

    // --wait keeps notify-send running until the notification is clicked or
    // dismissed; --print-id puts its id first, then the chosen action.
    // Arguments go straight to the process (no shell), after `--` so a title
    // can't read as a flag.
    auto *proc = new QProcess(this);
    QStringList args{QStringLiteral("--app-name=Little Arms"), QStringLiteral("--icon=little-arms"),
                     QStringLiteral("--action=default=Open"), QStringLiteral("--print-id"), QStringLiteral("--wait")};
    if (!replaceId.isEmpty())
        args << QStringLiteral("--replace-id=") + replaceId;
    args << QStringLiteral("--") << (title.isEmpty() ? QStringLiteral("Little Arms") : title) << body;
    proc->setProgram(QStringLiteral("notify-send"));
    proc->setArguments(args);
    m_pending.insert(key, Pending{proc, QString(), std::nullopt});
    m_order.append(key);

    connect(proc, &QProcess::readyReadStandardOutput, this, [this, proc, key] {
        // The id arrives first, while the notification is still up.
        auto it = m_pending.find(key);
        if (it == m_pending.end() || it->proc != proc || !it->id.isEmpty() || !proc->canReadLine())
            return;
        it->id = QString::fromUtf8(proc->readLine()).trimmed();
        if (it->next)
            sendQueued(key);
    });
    auto finish = [this, proc, key] {
        std::optional<Next> next;
        if (auto it = m_pending.find(key); it != m_pending.end() && it->proc == proc) {
            next = it->next;
            m_pending.erase(it);
            m_order.removeAll(key);
        }
        proc->deleteLater();
        // It ended before its id came (or failed): show the held one fresh.
        if (next)
            send(next->title, next->body, next->sessionId, next->windowId);
    };
    connect(proc, &QProcess::finished, this, [this, proc, sessionId, windowId, finish](int, QProcess::ExitStatus) {
        const QList<QByteArray> lines = proc->readAllStandardOutput().split('\n');
        if (lines.contains("default"))
            emit activated(sessionId, windowId);
        finish();
    });
    connect(proc, &QProcess::errorOccurred, this, [finish](QProcess::ProcessError e) {
        if (e == QProcess::FailedToStart)
            finish();
    });
    proc->start();
}

// kill() only asks; the helper is deleted once it has actually exited, so
// Qt never destroys a running process.
void Notifier::stopHelper(QObject *helper)
{
    auto *proc = qobject_cast<QProcess *>(helper);
    if (!proc)
        return;
    proc->disconnect(this);
    if (proc->state() == QProcess::NotRunning) {
        proc->deleteLater();
        return;
    }
    connect(proc, &QProcess::finished, proc, &QObject::deleteLater);
    // One still starting may fail to start instead of finishing.
    connect(proc, &QProcess::errorOccurred, proc, [proc](QProcess::ProcessError e) {
        if (e == QProcess::FailedToStart)
            proc->deleteLater();
    });
    proc->kill();
}

void Notifier::sendQueued(const QString &key)
{
    auto it = m_pending.find(key);
    if (it == m_pending.end() || !it->next)
        return;
    const Next next = *it->next;
    it->next.reset();
    send(next.title, next.body, next.sessionId, next.windowId);
}

void Notifier::playSound(const QString &kind, qreal volume)
{
    const qreal clamped = std::clamp(volume, 0.0, 1.0);
    if (clamped <= 0.01)
        return;

    QStringList candidates;
    if (kind == QLatin1String("error")) {
        candidates << QStringLiteral("/usr/share/sounds/freedesktop/stereo/dialog-error.oga")
                   << QStringLiteral("/usr/share/sounds/freedesktop/stereo/bell.oga");
    } else if (kind == QLatin1String("blocked")) {
        candidates << QStringLiteral("/usr/share/sounds/freedesktop/stereo/dialog-warning.oga")
                   << QStringLiteral("/usr/share/sounds/freedesktop/stereo/message-new-instant.oga")
                   << QStringLiteral("/usr/share/sounds/freedesktop/stereo/bell.oga");
    } else {
        candidates << QStringLiteral("/usr/share/sounds/freedesktop/stereo/complete.oga")
                   << QStringLiteral("/usr/share/sounds/freedesktop/stereo/message.oga")
                   << QStringLiteral("/usr/share/sounds/freedesktop/stereo/bell.oga");
    }
    QString soundFile;
    for (const QString &p : candidates) {
        if (QFile::exists(p)) {
            soundFile = p;
            break;
        }
    }
    if (soundFile.isEmpty())
        return;

    const QString pwPlay = QStandardPaths::findExecutable(QStringLiteral("pw-play"));
    if (!pwPlay.isEmpty()) {
        QProcess::startDetached(pwPlay, {QStringLiteral("--volume"), QString::number(clamped, 'f', 2), soundFile});
        return;
    }
    const QString paPlay = QStandardPaths::findExecutable(QStringLiteral("paplay"));
    if (!paPlay.isEmpty()) {
        const int paVol = static_cast<int>(std::round(clamped * 65536.0));
        QProcess::startDetached(paPlay, {QStringLiteral("--volume=") + QString::number(paVol), soundFile});
    }
}

QStringList Notifier::fontFamilies(bool monoOnly) const
{
    QStringList out;
    const QStringList all = QFontDatabase::families();
    for (const QString &family : all) {
        if (!monoOnly || QFontDatabase::isFixedPitch(family))
            out.append(family);
    }
    out.sort(Qt::CaseInsensitive);
    return out;
}

QStringList Notifier::fontStyles(const QString &family) const
{
    if (family.isEmpty())
        return {QStringLiteral("Regular")};
    QStringList styles = QFontDatabase::styles(family);
    if (styles.isEmpty())
        styles << QStringLiteral("Regular");
    return styles;
}

void Notifier::clipboardRequest(const QString &blockId, const QString &connection, bool bell)
{
    std::lock_guard lock(g_mutex);
    if (Notifier *n = g_notifier)
        QMetaObject::invokeMethod(n, [n, blockId, connection, bell] {
            emit n->clipboardRequested(blockId, connection, bell);
        }, Qt::QueuedConnection);
}

void Notifier::terminalNotification(const QString &blockId, const QString &title, const QString &body)
{
    // Created by QML on the GUI thread at startup; never create it here.
    std::lock_guard lock(g_mutex);
    Notifier *n = g_notifier;
    if (!n)
        return;
    QMetaObject::invokeMethod(n, [n, blockId, title, body] { emit n->terminalNotified(blockId, title, body); },
                              Qt::QueuedConnection);
}
