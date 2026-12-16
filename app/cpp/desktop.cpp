#include "desktop.h"

#include <QCoreApplication>
#include <QDBusConnection>
#include <QDBusConnectionInterface>
#include <QDBusMessage>
#include <QDBusPendingCallWatcher>
#include <QDBusPendingReply>
#include <QDir>
#include <QFile>
#include <QCursor>
#include <QGuiApplication>
#include <QScreen>
#include <QProcess>
#include <QSaveFile>
#include <QStandardPaths>

namespace {
const QString workspace = QStringLiteral("org.littlearms.Workspace");
const QString quick = QStringLiteral("org.littlearms.QuickTerminal");
const QString path = QStringLiteral("/Window");
const QString interfaceSettings = QStringLiteral("org.gnome.desktop.interface");
const QString overlayScrolling = QStringLiteral("overlay-scrolling");

bool sendActivation(const QString &service, const QString &url)
{
    auto request = QDBusMessage::createMethodCall(service, path, QStringLiteral("org.littlearms.Window"),
                                                 QStringLiteral("Activate"));
    request << url;
    return QDBusConnection::sessionBus().call(request, QDBus::Block, 1000).type() == QDBusMessage::ReplyMessage;
}

QString loginPath()
{
    return QStandardPaths::writableLocation(QStandardPaths::ConfigLocation)
        + QStringLiteral("/autostart/little-arms.desktop");
}
}

Desktop::Desktop(QObject *parent) : QObject(parent)
{
    const auto args = QCoreApplication::arguments();
    for (const auto &arg : args.mid(1)) {
        if (arg == "-e") break;
        if (arg == "--quick-terminal") m_quick = true;
        if (arg == "--new-window") m_new = true;
        if (arg.startsWith("rex://", Qt::CaseInsensitive)) m_link = arg;
    }
    // Qt Quick has no platform hint for permanent scrollbars. Respect an
    // explicit environment override, otherwise ask the desktop asynchronously.
    const auto overlay = qgetenv("GTK_OVERLAY_SCROLLING");
    if (overlay == "0" || overlay == "1") {
        m_persistentScrollbars = overlay == "0";
        return;
    }
    auto bus = QDBusConnection::sessionBus();
    if (!bus.isConnected()) return;
    const auto service = QStringLiteral("org.freedesktop.portal.Desktop");
    const auto portal = QStringLiteral("/org/freedesktop/portal/desktop");
    const auto settings = QStringLiteral("org.freedesktop.portal.Settings");
    bus.connect(service, portal, settings, "SettingChanged", this,
                SLOT(settingChanged(QString,QString,QDBusVariant)));
    auto read = QDBusMessage::createMethodCall(service, portal, settings, "ReadOne");
    read << interfaceSettings << overlayScrolling;
    auto *watcher = new QDBusPendingCallWatcher(bus.asyncCall(read), this);
    connect(watcher, &QDBusPendingCallWatcher::finished, this, [this](QDBusPendingCallWatcher *call) {
        const QDBusPendingReply<QDBusVariant> reply = *call;
        call->deleteLater();
        if (reply.isValid()) settingChanged(interfaceSettings, overlayScrolling, reply.value());
    });
}

void Desktop::settingChanged(const QString &group, const QString &key, const QDBusVariant &value)
{
    if (group != interfaceSettings || key != overlayScrolling || value.variant().typeId() != QMetaType::Bool)
        return;
    const bool persistent = !value.variant().toBool();
    if (persistent == m_persistentScrollbars) return;
    m_persistentScrollbars = persistent;
    emit persistentScrollbarsChanged();
}

bool Desktop::routeLaunch()
{
    auto bus = QDBusConnection::sessionBus();
    if (!bus.isConnected()) return false;
    const auto &service = m_quick ? ::quick : workspace;
    if (!bus.registerObject(path, this, QDBusConnection::ExportScriptableSlots)) return false;
    if (m_quick) {
        m_ownsQuick = bus.registerService(service);
        return !m_ownsQuick && sendActivation(service, {});
    }
    // A surviving workspace inherits session links when the first one exits.
    if (m_new || m_link.isEmpty()) {
        if (auto *interface = bus.interface())
            interface->registerService(service, QDBusConnectionInterface::QueueService);
        return false;
    }
    if (bus.registerService(service) || !bus.interface()) return false;
    if (sendActivation(service, m_link)) return true;
    bus.interface()->registerService(service, QDBusConnectionInterface::QueueService);
    return false;
}

void Desktop::Activate(const QString &url)
{
    if (m_quick && url.isEmpty()) emit toggleRequested();
    else if (!m_quick && url.startsWith("rex://", Qt::CaseInsensitive) && url.size() < 2048) emit activateLink(url);
}

QRect Desktop::displayArea(bool followPointer) const
{
    auto *display = followPointer ? QGuiApplication::screenAt(QCursor::pos()) : nullptr;
    if (!display) display = QGuiApplication::primaryScreen();
    return display ? display->availableGeometry() : QRect(0, 0, 1280, 800);
}

bool Desktop::launchQuick()
{
    if (m_quick) {
        emit toggleRequested();
        return true;
    }
    if (sendActivation(::quick, {})) return true;
    return QProcess::startDetached(QCoreApplication::applicationFilePath(), {"--quick-terminal"});
}

bool Desktop::restartQuick()
{
    // A host change needs a fresh workspace. The old shell stays on Rex.
    auto bus = QDBusConnection::sessionBus();
    if (!m_ownsQuick || !bus.unregisterService(::quick)) return false;
    m_ownsQuick = false;
    if (QProcess::startDetached(QCoreApplication::applicationFilePath(), {"--quick-terminal"}))
        return true;
    m_ownsQuick = bus.registerService(::quick);
    return false;
}

bool Desktop::newWindow(const QString &url)
{
    QStringList args{"--new-window"};
    if (!url.isEmpty()) args << url;
    return QProcess::startDetached(QCoreApplication::applicationFilePath(), args);
}

bool Desktop::atLogin() const
{
    QFile file(loginPath());
    return file.open(QIODevice::ReadOnly) && file.readAll().contains("X-Little-Arms-Autostart=true");
}

bool Desktop::setAtLogin(bool value)
{
    const QString target = loginPath();
    if (value == atLogin()) return true;
    if (!value) {
        if (!QFile::remove(target)) return false;
    } else {
        if (QFile::exists(target) || !QDir().mkpath(QFileInfo(target).absolutePath())) return false;
        QSaveFile file(target);
        const QByteArray entry =
            "[Desktop Entry]\nType=Application\nName=Little Arms\nExec=little-arms\n"
            "Terminal=false\nX-Little-Arms-Autostart=true\n";
        if (!file.open(QIODevice::WriteOnly) || file.write(entry) != entry.size() || !file.commit()) return false;
    }
    emit loginChanged();
    return true;
}
