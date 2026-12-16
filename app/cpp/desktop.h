#pragma once

#include <QDBusVariant>
#include <QObject>
#include <QRect>
#include <QString>
#include <QtQml/qqmlregistration.h>

// One D-Bus destination for session links, and a separate one for the
// drop-down window. Ordinary launches continue to create independent windows.
class Desktop : public QObject {
    Q_OBJECT
    QML_ELEMENT
    QML_SINGLETON
    Q_CLASSINFO("D-Bus Interface", "org.littlearms.Window")
    Q_PROPERTY(bool quick READ quick CONSTANT)
    Q_PROPERTY(QString link READ link CONSTANT)
    Q_PROPERTY(bool atLogin READ atLogin NOTIFY loginChanged)
    Q_PROPERTY(bool persistentScrollbars READ persistentScrollbars NOTIFY persistentScrollbarsChanged)
public:
    explicit Desktop(QObject *parent = nullptr);
    bool quick() const { return m_quick; }
    QString link() const { return m_link; }
    // Leave room for base64 and the request envelope in a 1 MiB message.
    Q_INVOKABLE bool clipboardTextFits(const QString &text) const {
        return text.size() <= 720 * 1024 && text.toUtf8().size() <= 720 * 1024;
    }
    Q_INVOKABLE bool routeLaunch();
    Q_INVOKABLE bool launchQuick();
    Q_INVOKABLE bool restartQuick();
    Q_INVOKABLE bool canHide() const { return m_ownsQuick; }
    Q_INVOKABLE QRect displayArea(bool followPointer) const;
    Q_INVOKABLE bool newWindow(const QString &url);
    bool atLogin() const;
    bool persistentScrollbars() const { return m_persistentScrollbars; }
    Q_INVOKABLE bool setAtLogin(bool value);

public slots:
    Q_SCRIPTABLE void Activate(const QString &url);

private slots:
    void settingChanged(const QString &group, const QString &key, const QDBusVariant &value);

signals:
    void activateLink(const QString &url);
    void toggleRequested();
    void loginChanged();
    void persistentScrollbarsChanged();

private:
    bool m_quick = false;
    bool m_new = false;
    bool m_ownsQuick = false;
    bool m_persistentScrollbars = false;
    QString m_link;
};
