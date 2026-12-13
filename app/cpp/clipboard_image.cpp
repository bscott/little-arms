#include "clipboard_image.h"

#include <QBuffer>
#include <QClipboard>
#include <QFile>
#include <QFileInfo>
#include <QGuiApplication>
#include <QImage>
#include <QImageReader>
#include <QMimeData>
#include <QPixmap>
#include <QPointer>
#include <QScopeGuard>
#include <QThread>
#include <QTimer>
#include <QUrl>
#include <QVariant>

#include <algorithm>
#include <memory>

#include <fcntl.h>
#include <sys/stat.h>
#include <unistd.h>

namespace {

// GUI thread only. A reservation covers capture and its worker,
// even if the owner is destroyed before the worker finishes.
bool g_clipboardImageBusy = false;
constexpr qint64 kMaxClipboardImageBytes = 16ll * 1024 * 1024;
constexpr qint64 kMaxClipboardPixelBytes = 128ll * 1024 * 1024;
constexpr qint64 kMaxClipboardPixels = 32ll * 1024 * 1024;
constexpr int kMaxClipboardSide = 16384;
constexpr qsizetype kMaxClipboardFileList = 64 * 1024;

const QString kClipboardGeometryError = QStringLiteral("Images are limited to 16,384 pixels per side and 33,554,432 pixels total.");
const QString kClipboardPixelBytesError = QStringLiteral("The decoded image exceeds the 128 MiB limit.");

struct ClipboardImageResult {
    QString name;
    QByteArray bytes;
    QString error;
};

bool clipboardImageSizeAllowed(const QSize &size)
{
    return size.isValid() && size.width() > 0 && size.height() > 0
        && size.width() <= kMaxClipboardSide && size.height() <= kMaxClipboardSide
        && qint64(size.width()) * size.height() <= kMaxClipboardPixels;
}

bool clipboardOriginalFormat(const QByteArray &format)
{
    return format == "png" || format == "jpeg" || format == "jpg" || format == "gif" || format == "webp";
}

QString clipboardHeaderError(QImageReader &reader, bool originalFile)
{
    reader.setDecideFormatFromContent(true);
    if (!reader.canRead())
        return QStringLiteral("The clipboard image is unreadable or its format is not supported.");
    const QByteArray format = reader.format().toLower();
    if (!clipboardOriginalFormat(format)) {
        if (originalFile)
            return QStringLiteral("The clipboard file must be a PNG, JPEG, GIF, or WebP image.");
        if (format != "bmp" && format != "tiff" && format != "ico")
            return QStringLiteral("The clipboard image format is not supported.");
    }
    const QSize size = reader.size();
    if (!clipboardImageSizeAllowed(size)) return kClipboardGeometryError;
    int depth = QImage::toPixelFormat(reader.imageFormat()).bitsPerPixel();
    // Not all handlers report their output format. Budget for the deepest output in that case.
    if (!depth) depth = format == "tiff" ? 128 : format == "png" ? 64 : 32;
    if (qint64(size.width()) * size.height() * std::max(32, depth) > kMaxClipboardPixelBytes * 8)
        return kClipboardPixelBytesError;
    return {};
}

// Keep no more than the upload limit. Let the PNG writer finish normally even
// on overflow: some Qt/libpng versions leak encoder state on a device write error.
class ClipboardPngBuffer : public QBuffer
{
public:
    using QBuffer::QBuffer;
    bool exceeded = false;

protected:
    qint64 writeData(const char *data, qint64 size) override
    {
        if (exceeded || size > kMaxClipboardImageBytes - pos()) {
            exceeded = true;
            return size;
        }
        return QBuffer::writeData(data, size);
    }
};

void encodeClipboardPng(const QImage &image, ClipboardImageResult &result)
{
    QByteArray png;
    ClipboardPngBuffer output(&png);
    output.open(QIODevice::WriteOnly);
    const bool saved = image.save(&output, "PNG");
    if (!saved || output.exceeded || png.isEmpty()) {
        result.error = output.exceeded ? QStringLiteral("The image exceeds the 16 MiB upload limit.")
                                       : QStringLiteral("Could not encode the clipboard image as PNG.");
        return;
    }
    result.name = QStringLiteral("clipboard-image.png");
    result.bytes = png;
}

// Validate the header before decoding. Files keep their original bytes;
// encoded clipboard images are decoded and re-encoded as PNG instead.
void prepareClipboardBytes(const QByteArray &bytes, const QString &fileName, ClipboardImageResult &result)
{
    QBuffer input;
    input.setData(bytes);
    input.open(QIODevice::ReadOnly);
    QImageReader reader(&input);
    result.error = clipboardHeaderError(reader, !fileName.isEmpty());
    if (!result.error.isEmpty()) return;
    const QByteArray format = reader.format().toLower();
    QSize outputSize = reader.size();
    if (fileName.isEmpty()) {
        reader.setAutoTransform(true);
        if (reader.transformation().testFlag(QImageIOHandler::TransformationRotate90))
            outputSize.transpose();
    }
    const QImage image = reader.read();
    if (image.isNull() || image.size() != outputSize) {
        result.error = QStringLiteral("The clipboard image is invalid or too large to decode.");
        return;
    }
    if (image.sizeInBytes() > kMaxClipboardPixelBytes) {
        result.error = kClipboardPixelBytesError;
        return;
    }
    if (fileName.isEmpty()) {
        encodeClipboardPng(image, result);
        return;
    }
    const QString extension = format == "jpeg" || format == "jpg" ? QStringLiteral("jpg")
                                                                    : QString::fromLatin1(format);
    const QString suffix = QFileInfo(fileName).suffix().toLower();
    bool safeName = !fileName.isEmpty() && fileName.toUtf8().size() <= 200;
    for (const QChar c : fileName)
        safeName = safeName && c.isPrint() && c != u'/' && c != u'\\';
    if (safeName && (suffix == extension || (extension == QLatin1String("jpg") && suffix == QLatin1String("jpeg"))))
        result.name = fileName;
    else
        result.name = QStringLiteral("clipboard-image.") + extension;
    result.bytes = bytes;
}

bool clipboardFileUnchanged(int fd, const struct stat &before)
{
    struct stat now{};
    return ::fstat(fd, &now) == 0 && S_ISREG(now.st_mode)
        && before.st_dev == now.st_dev && before.st_ino == now.st_ino && before.st_size == now.st_size
        && before.st_mtim.tv_sec == now.st_mtim.tv_sec && before.st_mtim.tv_nsec == now.st_mtim.tv_nsec
        && before.st_ctim.tv_sec == now.st_ctim.tv_sec && before.st_ctim.tv_nsec == now.st_ctim.tv_nsec;
}

void prepareClipboardFile(int pin, const QString &fileName, const struct stat &before, ClipboardImageResult &result)
{
    const auto closePin = qScopeGuard([pin] { ::close(pin); });
    // Reopen the held inode, never look up the original path again.
    const QByteArray pinnedPath = "/proc/self/fd/" + QByteArray::number(pin);
    const int fd = ::open(pinnedPath.constData(), O_RDONLY | O_NONBLOCK | O_CLOEXEC);
    QFile file;
    if (fd < 0 || !file.open(fd, QIODevice::ReadOnly, QFileDevice::AutoCloseHandle)) {
        if (fd >= 0) ::close(fd);
        result.error = QStringLiteral("Could not open the clipboard image file.");
        return;
    }
    const QString changed = QStringLiteral("The clipboard image file changed or could not be read.");
    if (!clipboardFileUnchanged(fd, before)) {
        result.error = changed;
        return;
    }
    const QByteArray bytes = file.read(qint64(before.st_size) + 1);
    if (file.error() != QFileDevice::NoError || bytes.size() != before.st_size || !clipboardFileUnchanged(fd, before)) {
        result.error = changed;
        return;
    }
    prepareClipboardBytes(bytes, fileName, result);
}

bool singleLocalImageUrl(const QList<QUrl> &urls)
{
    if (urls.size() != 1) return false;
    const QUrl &url = urls.constFirst();
    return url.isLocalFile() && (url.host().isEmpty() || url.host() == QLatin1String("localhost"))
        && clipboardOriginalFormat(QFileInfo(url.fileName()).suffix().toLatin1().toLower());
}

QList<QUrl> gnomeFileUrls(const QByteArray &data, bool &cut)
{
    const QList<QByteArray> lines = data.split('\n');
    const QByteArray action = lines.first().trimmed();
    if (action != "copy" && action != "cut") return {};
    cut = action == "cut";
    QList<QUrl> files;
    for (qsizetype i = 1; i < lines.size(); ++i) {
        QByteArray line = lines.at(i);
        if (line.endsWith('\r')) line.chop(1);
        if (line.isEmpty()) continue;
        if (!line.isValidUtf8()) return {};
        const QUrl url = QUrl::fromEncoded(line, QUrl::StrictMode);
        if (!url.isValid() || url.isRelative()) return {};
        files.append(url);
    }
    return files;
}

void startClipboardWorker(ClipboardImage *owner, const QString &token, int fd, const QString &fileName,
                          const struct stat &fileStat, const QByteArray &encoded, const QImage &image)
{
    auto result = std::make_shared<ClipboardImageResult>();
    QThread *worker = QThread::create([fd, fileName, fileStat, encoded, image, result] {
        if (fd >= 0)
            prepareClipboardFile(fd, fileName, fileStat, *result);
        else if (!encoded.isEmpty())
            prepareClipboardBytes(encoded, {}, *result);
        else
            encodeClipboardPng(image, *result);
    });
    worker->setParent(qApp); // The event loop may quit before the finished -> deleteLater call runs.
    QObject::connect(worker, &QThread::finished, qApp, [] { g_clipboardImageBusy = false; });
    QObject::connect(worker, &QThread::finished, owner, [owner, token, result] {
        emit owner->clipboardImageReady(token, result->name, result->bytes, result->error);
    });
    QObject::connect(worker, &QThread::finished, worker, &QObject::deleteLater);
    // shortcut: a stalled file read can delay shutdown, use a supervised process for cancellable I/O.
    QObject::connect(qApp, &QCoreApplication::aboutToQuit, worker, [worker] { worker->wait(); });
    worker->start();
}

QString startClipboardFileWorker(ClipboardImage *owner, const QString &token, const QUrl &url)
{
    const QString encoded = url.path(QUrl::FullyEncoded);
    const QString path = url.path(); // Ignore localhost rather than treating it as a network share.
    const QByteArray native = QFile::encodeName(path);
    // Qt may already have replaced malformed bytes before delivering the URL.
    if (!url.isValid() || url.authority() != url.host() || url.hasQuery() || url.hasFragment()
        || !encoded.startsWith(u'/') || encoded.startsWith(QLatin1String("//"))
        || encoded.contains(QLatin1String("%2F"), Qt::CaseInsensitive) || path.contains(QChar::ReplacementCharacter)
        || native.contains('\0') || native != QByteArray::fromPercentEncoding(encoded.toLatin1())) {
        return QStringLiteral("The clipboard file URL is invalid.");
    }
    // shortcut: slow metadata access can stall the GUI, use isolated I/O if a timeout is required.
    const int pin = ::open(native.constData(), O_PATH | O_CLOEXEC);
    if (pin < 0) return QStringLiteral("Could not open the clipboard image file.");
    auto closePin = qScopeGuard([pin] { ::close(pin); });
    struct stat fileStat{};
    if (::fstat(pin, &fileStat) != 0 || !S_ISREG(fileStat.st_mode))
        return QStringLiteral("The clipboard item is not a regular image file.");
    if (fileStat.st_size <= 0 || fileStat.st_size > kMaxClipboardImageBytes)
        return QStringLiteral("The image file is empty or exceeds the 16 MiB upload limit.");
    startClipboardWorker(owner, token, pin, url.fileName(), fileStat, {}, {});
    closePin.dismiss();
    return {};
}

} // namespace

ClipboardImage::ClipboardImage(QObject *parent) : QObject(parent) {}

bool ClipboardImage::prepareClipboardImage(const QString &token, bool allowImage)
{
    Q_ASSERT(QThread::currentThread() == qApp->thread());
    // Clipboard access can dispatch nested pastes. Release only our own reservation.
    const bool reserved = allowImage && !g_clipboardImageBusy;
    if (reserved) g_clipboardImageBusy = true;
    auto release = qScopeGuard([reserved] { if (reserved) g_clipboardImageBusy = false; });
    const auto fail = [&](const QString &error) {
        QTimer::singleShot(0, this, [this, token, error] { emit clipboardImageReady(token, {}, {}, error); });
        return true;
    };
    const auto busy = [&] { return fail(QStringLiteral("Another clipboard image is still being prepared.")); };
    const auto changed = [&] { return fail(QStringLiteral("The clipboard changed while capturing the image.")); };

    // shortcut: Qt retrieves clipboard offers synchronously, use bounded platform capture when available.
    QClipboard *clipboard = QGuiApplication::clipboard();
    bool sourceChanged = false;
    const auto connection = connect(clipboard, &QClipboard::changed, this, [&](QClipboard::Mode mode) {
        if (mode == QClipboard::Clipboard) sourceChanged = true;
    }, Qt::DirectConnection);
    const auto disconnect = qScopeGuard([&] { QObject::disconnect(connection); });
    const QMimeData *mime = clipboard->mimeData();
    if (sourceChanged) return changed();
    if (!mime) return false;
    QPointer<const QMimeData> mimeGuard(mime);
    const auto lostSource = [&] { return sourceChanged || !mimeGuard; };
    const QStringList formats = mime->formats();
    if (lostSource()) return changed();
    const QString gnome = QStringLiteral("x-special/gnome-copied-files");
    const QString kde = QStringLiteral("application/x-kde-cutselection");
    const bool gnomeFiles = formats.contains(gnome), kdeFiles = formats.contains(kde);
    const QString qtImage = QStringLiteral("application/x-qt-image");
    bool tryQtPixels = formats.contains(qtImage);
    QStringList imageFormats;
    for (const QString &format : formats) {
        if (format.compare(QLatin1String("image/png"), Qt::CaseInsensitive) == 0
            || format.compare(QLatin1String("image/x-png"), Qt::CaseInsensitive) == 0)
            imageFormats.prepend(format);
        else if (format.startsWith(QLatin1String("image/"), Qt::CaseInsensitive))
            imageFormats.append(format);
    }
    if (tryQtPixels) imageFormats.append(qtImage);
    const bool hasUrls = formats.contains(QStringLiteral("text/uri-list"));

    // A marked file may have a preview. An unmarked bitmap may be a crop of its cooffered URL.
    if (!gnomeFiles && !kdeFiles) {
        if (imageFormats.isEmpty()) return false;
        if (!reserved) return busy();
        QByteArray encoded;
        QImage image;
        QString error;
        for (const QString &format : imageFormats) {
            if (format.startsWith(QLatin1String("image/svg"), Qt::CaseInsensitive)) {
                if (error.isEmpty()) error = QStringLiteral("The clipboard image format is not supported.");
                continue;
            }
            const QByteArray bytes = mime->data(format);
            if (lostSource()) return changed();
            if (bytes.isEmpty()) continue;
            // Wayland can expose the same encoded offer as x-qt-image. Don't let imageData() decode it unchecked.
            if (format == qtImage) tryQtPixels = false;
            if (bytes.size() > kMaxClipboardImageBytes) {
                error = QStringLiteral("The clipboard image exceeds the 16 MiB upload limit.");
                continue;
            }
            QBuffer input;
            input.setData(bytes);
            input.open(QIODevice::ReadOnly);
            QImageReader reader(&input);
            error = clipboardHeaderError(reader, false);
            if (error.isEmpty()) {
                // A provider can lend external storage; the worker needs an owned snapshot.
                encoded = QByteArray(bytes.constData(), bytes.size());
                break;
            }
        }
        if (encoded.isEmpty() && tryQtPixels) {
            const QVariant value = mime->imageData();
            if (lostSource()) return changed();
            if (value.metaType().id() == QMetaType::QImage) {
                image = value.value<QImage>();
            } else if (value.metaType().id() == QMetaType::QPixmap) {
                const QPixmap pixmap = value.value<QPixmap>();
                if (!pixmap.isNull() && !clipboardImageSizeAllowed(pixmap.size())) return fail(kClipboardGeometryError);
                image = pixmap.toImage();
            }
            if (!image.isNull()) {
                if (!clipboardImageSizeAllowed(image.size())) return fail(kClipboardGeometryError);
                if (image.sizeInBytes() > kMaxClipboardPixelBytes) return fail(kClipboardPixelBytesError);
                image = image.copy();
                if (image.isNull()) return fail(QStringLiteral("Could not capture the clipboard image."));
            }
        }
        if (!encoded.isEmpty() || !image.isNull()) {
            startClipboardWorker(this, token, -1, {}, {}, encoded, image);
            release.dismiss();
            return true;
        }
        if (!error.isEmpty()) return fail(error);
        if (!hasUrls) return fail(QStringLiteral("The clipboard image is unreadable or its format is not supported."));
        return false; // An empty pixel offer alongside an unmarked URI is still just a link.
    }

    QList<QUrl> urls;
    if (hasUrls) {
        urls = mime->urls();
        if (lostSource()) return changed();
        if (!urls.isEmpty() && !singleLocalImageUrl(urls)) return false;
    }
    bool gnomeCut = false;
    if (gnomeFiles) {
        const QByteArray data = mime->data(gnome);
        if (lostSource()) return changed();
        if (data.size() > kMaxClipboardFileList)
            return fail(QStringLiteral("The clipboard file list is too large."));
        const QList<QUrl> files = gnomeFileUrls(data, gnomeCut);
        if (urls.isEmpty()) {
            // Portals can advertise an empty URI list; the GNOME list then stands alone.
            if (files.isEmpty()) return fail(QStringLiteral("The clipboard file list is invalid."));
            if (!singleLocalImageUrl(files)) return false;
            urls = files;
        } else if (files != urls) {
            return false;
        }
    }
    if (urls.isEmpty()) return false;
    if (kdeFiles) {
        const QByteArray intent = mime->data(kde);
        if (lostSource()) return changed();
        if ((intent != "0" && intent != "1") || (gnomeFiles && gnomeCut != (intent == "1"))) return false;
    }
    if (!reserved) return busy();
    const QString error = startClipboardFileWorker(this, token, urls.constFirst());
    if (!error.isEmpty()) return fail(error);
    release.dismiss();
    return true;
}
