#include "clipboard_image.h"

#include <QBuffer>
#include <QClipboard>
#include <QDir>
#include <QElapsedTimer>
#include <QFile>
#include <QFileInfo>
#include <QGuiApplication>
#include <QImage>
#include <QImageReader>
#include <QMetaMethod>
#include <QMimeData>
#include <QPixmap>
#include <QRandomGenerator>
#include <QTemporaryDir>
#include <QThread>
#include <QTimer>
#include <QTransform>
#include <QUrl>
#include <QVariant>

#include <cassert>
#include <cerrno>
#include <cstdio>
#include <sys/inotify.h>
#include <unistd.h>

namespace {
constexpr qsizetype maxBytes = 16 * 1024 * 1024;

struct Result {
    QString name;
    QByteArray bytes;
    QString error;
};

class Offer : public QMimeData {
public:
    explicit Offer(const QUrl &url = {}) { if (!url.isEmpty()) setUrls({url}); }
    mutable QStringList reads;
    mutable bool askedForPixels = false;
    QString changeDuring;
    QVariant retrieveData(const QString &type, QMetaType preferred) const override {
        reads.append(type);
        if (type == "application/x-qt-image" && preferred.id() == QMetaType::QImage) askedForPixels = true;
        if (type == changeDuring) emit QGuiApplication::clipboard()->changed(QClipboard::Clipboard);
        return QMimeData::retrieveData(type, preferred);
    }
};

} // namespace

int main(int argc, char **argv) {
    QGuiApplication app(argc, argv);
    assert(app.platformName() == "offscreen");
    QClipboard *clip = app.clipboard();
    QString readyToken;
    Result result;
    ClipboardImage source;
    assert(source.metaObject()->indexOfClassInfo("QML.Element") >= 0);
    for (const char *signature : {"prepareClipboardImage(QString)", "prepareClipboardImage(QString,bool)"}) {
        const int index = source.metaObject()->indexOfMethod(signature);
        assert(index >= 0 && source.metaObject()->method(index).returnMetaType().id() == QMetaType::Bool);
    }
    assert(source.metaObject()->indexOfSignal("clipboardImageReady(QString,QString,QByteArray,QString)") >= 0);
    QObject::connect(&source, &ClipboardImage::clipboardImageReady, &source,
                     [&](const QString &token, const QString &name, const QByteArray &bytes, const QString &error) {
        assert(QThread::currentThread() == app.thread() && readyToken.isEmpty());
        if (error.isEmpty()) assert(!name.isEmpty() && !bytes.isEmpty() && bytes.size() <= maxBytes);
        else assert(name.isEmpty() && bytes.isEmpty());
        readyToken = token;
        result = {name, bytes, error};
    }, Qt::DirectConnection);
    auto takeResult = [&](const QString &token = "test") {
        QElapsedTimer timer;
        timer.start();
        while (readyToken.isEmpty() && timer.elapsed() < 15000) { QCoreApplication::processEvents(); QThread::msleep(1); }
        assert(readyToken == token);
        readyToken.clear();
        return result;
    };
    QTemporaryDir dir;
    assert(dir.isValid());
    const QString path = dir.filePath(QStringLiteral("original #%1.png").arg(QChar(0xe9)));
    const QUrl url = QUrl::fromLocalFile(path);
    QImage original(6, 4, QImage::Format_RGB32), crop(2, 1, QImage::Format_RGB32);
    original.fill(Qt::red); crop.fill(Qt::blue);
    assert(original.save(path, "PNG", 100)); // Avoid the default encoder settings for the exact-byte check.
    QFile file(path);
    assert(file.open(QIODevice::ReadOnly));
    const QByteArray originalBytes = file.readAll();
    file.close();
    const QString gnome = "x-special/gnome-copied-files", kde = "application/x-kde-cutselection", qt = "application/x-qt-image";
    auto probe = [&](Offer *offer, bool allow = true) {
        clip->setMimeData(offer);
        return allow ? source.prepareClipboardImage("test") : source.prepareClipboardImage("test", false);
    };
    auto capture = [&](Offer *offer, bool allow = true) {
        assert(probe(offer, allow) && readyToken.isEmpty());
        return takeResult();
    };
    auto assertClosed = [](const QString &path) {
        const QDir fds("/proc/self/fd");
        for (const auto &entry : fds.entryList(QDir::AllEntries | QDir::System))
            assert(QFile::symLinkTarget(fds.filePath(entry)) != path);
    };
    auto expectText = [&](Offer *offer, bool allow = true) {
        assert(!probe(offer, allow) && !offer->reads.contains(qt) && !offer->reads.contains("text/plain"));
    };
    auto expectError = [](const Result &r, const QString &error) {
        assert(r.name.isEmpty() && r.bytes.isEmpty() && r.error == error);
    };
    auto checkCrop = [&](const Result &r) {
        assert(r.name == "clipboard-image.png" && r.error.isEmpty());
        assert(QImage::fromData(r.bytes, "PNG").convertToFormat(crop.format()) == crop);
    };
    auto expectCrop = [&](Offer *offer) { checkCrop(capture(offer)); };
    auto mixed = [&](const QUrl &u) { auto *m = new Offer(u); m->setImageData(crop); m->setText("caption"); return m; };
    const QString busy = "Another clipboard image is still being prepared.";
    const QUrl remote("https://example.invalid/image.png");
    const auto noOpens = [](int fd) {
        char events[4096];
        assert(::read(fd, events, sizeof(events)) == -1 && errno == EAGAIN);
    };
    const int watch = ::inotify_init1(IN_NONBLOCK | IN_CLOEXEC);
    assert(watch >= 0 && ::inotify_add_watch(watch, QFile::encodeName(path), IN_OPEN) >= 0);
    const QString basename = QFileInfo(path).fileName();
    QFile plain(dir.filePath("ordinary.txt"));
    assert(plain.open(QIODevice::WriteOnly) && plain.write("plain text") == 10);
    plain.close();
    assert(::inotify_add_watch(watch, QFile::encodeName(plain.fileName()), IN_OPEN) >= 0);
    const QUrl plainUrl = QUrl::fromLocalFile(plain.fileName());
    const QString replacement = dir.filePath("replacement.png");
    assert(crop.save(replacement));
    assert(::inotify_add_watch(watch, QFile::encodeName(replacement), IN_OPEN) >= 0);
    const QUrl other = QUrl::fromLocalFile(replacement);
    const QByteArray copy = "copy\n" + url.toEncoded();
    for (bool allow : {true, false}) {
        auto *m = new Offer; m->setText(path);
        assert(!probe(m, allow) && m->reads.isEmpty());
        m = new Offer(url);
        assert(!probe(m, allow) && m->reads.isEmpty());
        m = mixed(plainUrl); m->setData(gnome, "copy\n" + plainUrl.toEncoded());
        assert(!probe(m, allow) && m->reads == QStringList{"text/uri-list"});
        m = new Offer; m->setUrls({url, plainUrl}); m->setText("two links");
        assert(!probe(m, allow) && m->reads.isEmpty());
        m = mixed(url); m->setUrls({url, other}); m->setData(kde, "0");
        assert(!probe(m, allow) && m->reads == QStringList{"text/uri-list"});
        m = mixed({}); m->setData(gnome, copy + "\n" + other.toEncoded()); expectText(m, allow);

        // Neither a valid URI nor a valid KDE marker rescues conflicting GNOME data.
        for (const auto &payload : {"copy\n" + other.toEncoded(), copy + "\n" + other.toEncoded(),
                                    "cut\n" + url.toEncoded(), "move\n" + url.toEncoded()}) {
            m = mixed(url); m->setData(gnome, payload); m->setData(kde, "0"); expectText(m, allow);
        }
        m = mixed(url); m->setData(kde, "0\n"); expectText(m, allow);
        m = mixed(url); m->setData(gnome, copy); m->setData(kde, QByteArray("0\0x", 3)); expectText(m, allow);
        m = mixed({}); m->setData(kde, "0"); expectText(m, allow);
        m = mixed(remote); m->setData(gnome, copy); expectText(m, allow);
        for (const QUrl &u : {remote, QUrl("file://other.invalid/tmp/image.png")}) {
            m = mixed(u); m->setData(kde, "0"); expectText(m, allow);
            m = mixed({}); m->setData(gnome, "copy\n" + u.toEncoded()); expectText(m, allow);
        }
    }
    auto *m = mixed(url); m->setData(gnome, copy);
    expectError(capture(m, false), busy); assert(!m->reads.contains(qt) && !m->reads.contains("text/plain"));
    for (const QString &format : QStringList{"text/uri-list", gnome, kde}) {
        m = mixed(url); m->setData(gnome, copy); m->setData(kde, "0"); m->changeDuring = format;
        expectError(capture(m), "The clipboard changed while capturing the image.");
    }
    // A second paste dispatched inside a marker read sees the outer capture's reservation.
    {
        ClipboardImage outer;
        m = mixed(url); m->setData(kde, "0"); m->changeDuring = kde; clip->setMimeData(m);
        QObject::connect(clip, &QClipboard::changed, &outer, [&] {
            m->changeDuring.clear();
            assert(source.prepareClipboardImage("nested"));
        });
        assert(outer.prepareClipboardImage("outer"));
    }
    expectError(takeResult("nested"), busy);
    m = mixed(url); m->setData(gnome, copy + QByteArray(64 * 1024, '\n'));
    expectError(capture(m), "The clipboard file list is too large.");
    m = new Offer; m->setData(gnome, "copy\nrelative.png");
    expectError(capture(m), "The clipboard file list is invalid.");
    for (const QUrl &u : {url, plainUrl, remote}) {
        m = mixed(u); expectCrop(m);
        assert(!m->reads.contains("text/uri-list") && !m->reads.contains("text/plain"));
    }
    m = new Offer(url); m->setData("image/png", "bad crop");
    assert(!capture(m).error.isEmpty() && !m->reads.contains("text/uri-list"));
    m = new Offer(url); m->setData("image/png", {}); m->setImageData(QImage());
    assert(!probe(m) && !m->reads.contains("text/uri-list"));
    noOpens(watch);
    for (const auto &p : {path, replacement, plain.fileName()}) assertClosed(p);
    ::close(watch);

    auto encoded = [](const QImage &image, const char *format) {
        QByteArray bytes;
        QBuffer buffer(&bytes);
        assert(buffer.open(QIODevice::WriteOnly) && image.save(&buffer, format));
        return bytes;
    };
    const QByteArray bmp = encoded(crop, "BMP");
    m = new Offer; m->setData(qt, bmp); expectCrop(m); assert(!m->askedForPixels);
    m = new Offer(url); m->setData("image/png", "bogus header"); m->setData("image/x-custom", bmp); expectCrop(m);
    m = new Offer(remote); m->setData("image/png", QByteArray(maxBytes + 1, 'x')); m->setData("image/bmp", bmp); expectCrop(m);
    QImage wideImage(16385, 1, QImage::Format_RGB32); wideImage.fill(Qt::red);
    m = new Offer; m->setData("image/png", encoded(wideImage, "PNG")); m->setData("image/bmp", bmp); expectCrop(m);
    m = new Offer; m->setData("image/png", "bogus"); m->setImageData(QPixmap::fromImage(crop)); expectCrop(m);
    m = new Offer(url); m->setData("image/svg+xml", "<svg/>");
    expectError(capture(m), "The clipboard image format is not supported.");
    m = new Offer; m->setData("image/png", bmp); m->changeDuring = "image/png";
    expectError(capture(m), "The clipboard changed while capturing the image.");

    // The provider can lend storage until capture returns. Replacing it must not change the result.
    {
        QByteArray backing(bmp.constData(), bmp.size());
        m = new Offer; m->setData("image/bmp", QByteArray::fromRawData(backing.constData(), backing.size()));
        assert(probe(m));
        clip->clear();
        backing.fill('x');
    }
    checkCrop(takeResult());
    {
        QImage backing = crop.copy();
        m = new Offer;
        m->setImageData(QImage(backing.bits(), backing.width(), backing.height(), backing.bytesPerLine(), backing.format()));
        assert(probe(m));
        clip->clear();
        backing.fill(Qt::red);
    }
    checkCrop(takeResult());

    // PNG output can hit the cap after writing a prefix. None of that prefix may escape on error.
    QImage noise(2304, 2048, QImage::Format_RGBA8888);
    QRandomGenerator(42).fillRange(reinterpret_cast<quint32 *>(noise.bits()), noise.sizeInBytes() / sizeof(quint32));
    m = new Offer; m->setImageData(noise);
    expectError(capture(m), "The image exceeds the 16 MiB upload limit.");

    QUrl localhost = url; localhost.setHost("localhost");
    for (int mask : {1, 2, 3}) {
        m = mixed(localhost);
        if (mask & 1) m->setData(gnome, "cut\r\n" + localhost.toEncoded() + "\r\n");
        if (mask & 2) m->setData(kde, "1");
        const auto r = capture(m);
        assert(!m->reads.contains(qt) && !m->reads.contains("text/plain"));
        assert(r.error.isEmpty() && r.name == basename && r.bytes == originalBytes);
    }

    QImage photo = original;
    photo.setPixelColor(0, 0, Qt::white);
    QByteArray jpeg = encoded(photo, "JPEG");
    const QImage clockwise = QImage::fromData(jpeg, "JPEG").transformed(QTransform().rotate(90));
    assert(clockwise.size() == photo.size().transposed());
    // Insert an EXIF APP1 segment with orientation 6 immediately after the JPEG start marker.
    jpeg.insert(2, QByteArray::fromHex("ffe100224578696600004d4d002a00000008000101120003000000010006000000000000"));
    m = new Offer; m->setData("image/jpeg", jpeg);
    auto rotated = capture(m);
    assert(rotated.error.isEmpty() && rotated.name == "clipboard-image.png");
    QBuffer png(&rotated.bytes); assert(png.open(QIODevice::ReadOnly));
    QImageReader reader(&png);
    assert(reader.format() == "png" && reader.transformation() == QImageIOHandler::TransformationNone);
    assert(reader.read().convertToFormat(clockwise.format()) == clockwise);

    auto copiedFile = [&](const QString &name, const QByteArray &bytes) {
        QFile f(dir.filePath(name));
        assert(f.open(QIODevice::WriteOnly) && f.write(bytes) == bytes.size());
        f.close();
        auto *offer = mixed(QUrl::fromLocalFile(f.fileName()));
        offer->setData(kde, "0");
        return capture(offer);
    };
    auto expectOriginal = [&](const QString &name, const QByteArray &bytes) {
        const auto r = copiedFile(name, bytes);
        assert(r.error.isEmpty() && r.name == name && r.bytes == bytes);
    };
    const QString geometryLimit = "Images are limited to 16,384 pixels per side and 33,554,432 pixels total.";
    const QString decodedLimit = "The decoded image exceeds the 128 MiB limit.";
    {
        QImage tall(3628, 8356, QImage::Format_ARGB32);
        tall.fill(Qt::blue); tall.setPixelColor(0, tall.height() - 1, Qt::transparent);
        m = new Offer; m->setImageData(tall);
        const auto r = capture(m);
        assert(r.error.isEmpty() && r.name == "clipboard-image.png");
        assert(QImage::fromData(r.bytes, "PNG").convertToFormat(tall.format()) == tall);
        expectOriginal("tall.png", r.bytes);
    }
    {
        QImage edge(16384, 2048, QImage::Format_Grayscale8); edge.fill(Qt::white);
        expectOriginal("at-limit.png", encoded(edge, "PNG"));
        expectError(copiedFile("wide.png", encoded(wideImage, "PNG")), geometryLimit);
        QImage over(4051, 8283, QImage::Format_Grayscale8); over.fill(Qt::white); // 33,554,433 pixels.
        expectError(copiedFile("over.png", encoded(over, "PNG")), geometryLimit);
    }
    {
        QImage deep(4096, 4097, QImage::Format_RGBA64); deep.fill(Qt::blue);
        m = new Offer; m->setImageData(deep); expectError(capture(m), decodedLimit);
        const QByteArray png = encoded(deep, "PNG");
        expectError(copiedFile("deep.png", png), decodedLimit);
        // Fallback only happens during header selection, not after a failed decode in the worker.
        m = new Offer; m->setData("image/png", png); m->setData("image/bmp", bmp); expectCrop(m);
        m = new Offer; m->setData("image/png", png); m->setImageData(crop); expectCrop(m); assert(m->askedForPixels);
        m = new Offer; m->setData("image/png", png); m->setData(qt, png);
        expectError(capture(m), decodedLimit); assert(!m->askedForPixels);
    }
    expectError(copiedFile("large.png", QByteArray(maxBytes + 1, 'x')), "The image file is empty or exceeds the 16 MiB upload limit.");
    std::puts("PASS: tall bitmap and copied PNG, inclusive side/pixel limits, high-depth preflight and encoded byte cap");
    expectOriginal("small-16bit.png", encoded(crop.convertToFormat(QImage::Format_RGBA64), "PNG"));
    expectOriginal("photo.jpeg", jpeg);
    // Qt's GIF plugin only reads, so supply a complete one-pixel GIF.
    expectOriginal("pixel.gif", QByteArray::fromBase64("R0lGODlhAQABAIAAAAAAAP///ywAAAAAAQABAAACAkwBADs="));
    // A fixed one-pixel WebP tests the reader without requiring a WebP writer.
    const QByteArray webp = QByteArray::fromBase64(
        "UklGRjgAAABXRUJQVlA4ICwAAACQAQCdASoBAAEAAgA0JaACdLoAA5gA/vmTb/+QH/+QH/+QH/8gP+IXeyAwAA==");
    if (QImageReader::supportedImageFormats().contains("webp")) {
        expectOriginal("pixel.webp", webp);
        std::puts("PASS: copied WebP preserved byte-for-byte");
    } else {
        expectError(copiedFile("pixel.webp", webp), "The clipboard image is unreadable or its format is not supported.");
        std::puts("PASS: copied WebP rejected without a WebP reader");
    }
    expectError(copiedFile("broken.png", "not an image"), "The clipboard image is unreadable or its format is not supported.");
    expectError(copiedFile("disguised.png", bmp), "The clipboard file must be a PNG, JPEG, GIF, or WebP image.");
    std::puts("PASS: byte-exact marked PNG/JPEG/GIF, EXIF-rotated bitmap, malformed/unsupported file rejection");

    // Some Wayland portal offers advertise URI data but provide only the GNOME list.
    for (bool withKde : {false, true}) {
        m = new Offer; m->setData("text/uri-list", {}); m->setData(gnome, copy);
        if (withKde) m->setData(kde, "0");
        assert(capture(m).bytes == originalBytes);
    }

    // A lossy conversion or NUL truncation would open a real, different synthetic file.
    const QByteArray parent = QUrl::fromLocalFile(dir.path() + "/").toEncoded();
    const QString lossy = dir.filePath(QString(QChar::ReplacementCharacter) + ".png");
    assert(original.save(lossy));
    const int invalidOpens = ::inotify_init1(IN_NONBLOCK | IN_CLOEXEC);
    assert(invalidOpens >= 0);
    for (const auto &filePath : {path, lossy})
        assert(::inotify_add_watch(invalidOpens, QFile::encodeName(filePath), IN_OPEN) >= 0);
    const QString invalid = "The clipboard file URL is invalid.";
    for (const QUrl &u : {QUrl::fromEncoded(parent + "%FF.png"), QUrl::fromEncoded(url.toEncoded() + "%00suffix.png"),
                          QUrl("file::/resource.png"), QUrl("file:relative.png"), QUrl::fromEncoded(parent + "sub%2Fimage.png")}) {
        m = mixed(u); m->setData(kde, "0");
        expectError(capture(m), invalid); assert(!m->reads.contains(qt));
    }
    assert(!probe(new Offer(QUrl::fromEncoded(url.toEncoded() + "%00"))));
    m = mixed(QUrl::fromEncoded(url.toEncoded() + "%00suffix")); m->setData(kde, "0");
    assert(!probe(m) && m->reads == QStringList{"text/uri-list"});
    noOpens(invalidOpens);
    ::close(invalidOpens);

    m = mixed(QUrl::fromLocalFile(dir.filePath("missing.png"))); m->setData(kde, "0");
    expectError(capture(m), "Could not open the clipboard image file.");
    const QString directory = dir.filePath("directory.png");
    assert(QDir().mkdir(directory));
    m = mixed(QUrl::fromLocalFile(directory)); m->setData(kde, "1");
    expectError(capture(m), "The clipboard item is not a regular image file.");
    assertClosed(directory);

    // Changing both the clipboard and path must not redirect the already-started worker.
    const int replacementEvents = ::inotify_init1(IN_NONBLOCK | IN_CLOEXEC);
    assert(replacementEvents >= 0 && ::inotify_add_watch(replacementEvents, QFile::encodeName(replacement), IN_OPEN) >= 0);
    m = new Offer(url); m->setData(kde, "0"); clip->setMimeData(m);
    assert(source.prepareClipboardImage("pinned"));
    clip->clear();
    assert(QFile::rename(path, path + ".moved") && QFile::rename(replacement, path));
    const auto r = takeResult("pinned");
    if (r.error.isEmpty()) assert(r.name == basename && r.bytes == originalBytes);
    else expectError(r, "The clipboard image file changed or could not be read."); // Rename can change ctime.
    noOpens(replacementEvents);
    assertClosed(path + ".moved");

    // The worker owns both the pin and the reservation even after its signal receiver is gone.
    assert(::inotify_add_watch(replacementEvents, QFile::encodeName(path), IN_CLOSE_NOWRITE) >= 0);
    {
        ClipboardImage owner;
        m = new Offer(url); m->setData(kde, "0"); clip->setMimeData(m);
        assert(owner.prepareClipboardImage("orphaned"));
    }
    m = mixed(url); assert(probe(m) && m->reads.isEmpty());
    QTimer::singleShot(0, &app, &QCoreApplication::quit);
    assert(app.exec() == 0);
    expectError(takeResult(), busy);
    inotify_event event{};
    assert(::read(replacementEvents, &event, sizeof(event)) == sizeof(event) && (event.mask & IN_CLOSE_NOWRITE));
    assertClosed(path);
    ::close(replacementEvents);
    std::puts("PASS: clipboard admission, source selection, raster headers, URL validation, bounded raw bytes and descriptor lifetime");
}
