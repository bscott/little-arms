#pragma once

#include <QHash>
#include <QList>
#include <QObject>
#include <QString>

#include <optional>
#include <QtQml/qqmlregistration.h>

class QQmlEngine;
class QJSEngine;

// Desktop notifications through notify-send, which every Omarchy desktop
// (mako, swaync, dunst) answers. Clicking a notification's default action
// emits `activated` with what was passed in, so the app can open that tab.
//
// Terminals hand OSC 9 / OSC 777 notifications here from the network
// thread; they reach QML as `terminalNotified` on the GUI thread.
//
// A tab has at most one notification up: a new one replaces it on screen.
// Only a few wait for a click at once; past that the oldest stops waiting.
class Notifier : public QObject
{
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON
    // notify-send is installed (libnotify). Without it nothing can be sent.
    Q_PROPERTY(bool available READ available CONSTANT)

public:
    explicit Notifier(QObject *parent = nullptr);
    ~Notifier() override;
    static Notifier *instance();
    static Notifier *create(QQmlEngine *, QJSEngine *);

    bool available() const;
    Q_INVOKABLE void send(const QString &title, const QString &body, const QString &sessionId,
                          const QString &windowId);
    // Play a short freedesktop alert sound for program activity (blocked/error/done).
    Q_INVOKABLE void playSound(const QString &kind, qreal volume);
    // Installed fonts from Qt's font database (for Settings > Terminal > Typography).
    Q_INVOKABLE QStringList fontFamilies(bool monoOnly) const;
    Q_INVOKABLE QStringList fontStyles(const QString &family) const;

    // Any thread.
    static void clipboardRequest(const QString &blockId, const QString &connection, bool bell);
    static void terminalNotification(const QString &blockId, const QString &title, const QString &body);

signals:
    void activated(const QString &sessionId, const QString &windowId);
    void clipboardRequested(const QString &blockId, const QString &connection, bool bell);
    void terminalNotified(const QString &blockId, const QString &title, const QString &body);

private:
    struct Next {
        QString title, body, sessionId, windowId;
    };
    struct Pending {
        QObject *proc = nullptr;
        QString id; // the notification id notify-send printed, for replacing it
        // A newer notification for the tab, held until `id` arrives so it
        // can replace this one instead of showing beside it.
        std::optional<Next> next;
    };
    void sendQueued(const QString &key);
    void stopHelper(QObject *helper);
    QHash<QString, Pending> m_pending; // by tab
    QList<QString> m_order;            // tabs, oldest first
};
