#pragma once

#include <QByteArray>
#include <QObject>
#include <QString>
#include <QtQml/qqmlregistration.h>

// A long-lived GUI-thread owner for local clipboard image and file offers.
class ClipboardImage : public QObject
{
    Q_OBJECT
    QML_ELEMENT

public:
    explicit ClipboardImage(QObject *parent = nullptr);

    // GUI thread: true awaits clipboardImageReady (image or error); false uses normal text paste.
    // With allowImage=false, classify the offer but do not capture an image or pin a file.
    Q_INVOKABLE bool prepareClipboardImage(const QString &token, bool allowImage = true);

signals:
    // At most 16 MiB of PNG or original file bytes, or an error with empty name/bytes.
    void clipboardImageReady(const QString &token, const QString &name, const QByteArray &bytes, const QString &error);
};
