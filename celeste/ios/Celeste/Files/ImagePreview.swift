#if canImport(UIKit)
import SwiftUI
import UIKit

/// Decodes base64 image data from the preview endpoint and shows it in a
/// pinch-to-zoom, double-tap-to-zoom scroll view.
struct ImagePreview: View {
    let name: String
    @State private var image: UIImage?

    init(data: Data, name: String) {
        self.name = name
        _image = State(initialValue: UIImage(data: data))
    }

    var body: some View {
        if let image {
            ZoomableImage(image: image, label: name)
        } else {
            ContentUnavailableView(
                "Can't Display Image",
                systemImage: "photo.badge.exclamationmark",
                description: Text("The image data couldn't be decoded.")
            )
        }
    }
}

struct ZoomableImage: UIViewRepresentable {
    let image: UIImage
    var label: String = "Image preview"

    func makeUIView(context: Context) -> ZoomingScrollView {
        let view = ZoomingScrollView()
        view.display(image: image, label: label)
        return view
    }

    func updateUIView(_ view: ZoomingScrollView, context: Context) {
        view.display(image: image, label: label)
    }
}

/// Fits the image on screen and allows pinch and double-tap zoom, keeping the
/// image centred while it is smaller than the view.
final class ZoomingScrollView: UIScrollView, UIScrollViewDelegate {
    private let imageView = UIImageView()
    private var currentImage: UIImage?
    private var fittedBounds = CGSize.zero

    override init(frame: CGRect) {
        super.init(frame: frame)
        delegate = self
        showsVerticalScrollIndicator = true
        showsHorizontalScrollIndicator = true
        bouncesZoom = true
        decelerationRate = .fast
        backgroundColor = .secondarySystemBackground
        contentInsetAdjustmentBehavior = .never
        imageView.contentMode = .scaleAspectFit
        imageView.isUserInteractionEnabled = true
        imageView.isAccessibilityElement = true
        addSubview(imageView)
        let doubleTap = UITapGestureRecognizer(target: self, action: #selector(toggleZoom(_:)))
        doubleTap.numberOfTapsRequired = 2
        imageView.addGestureRecognizer(doubleTap)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func display(image: UIImage, label: String) {
        imageView.accessibilityLabel = label
        guard currentImage !== image else { return }
        currentImage = image
        imageView.image = image
        fittedBounds = .zero
        setNeedsLayout()
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        guard let image = currentImage, bounds.width > 0, bounds.height > 0,
              image.size.width > 0, image.size.height > 0 else { return }
        if bounds.size != fittedBounds {
            fittedBounds = bounds.size
            fit(image)
        }
        centerImage()
    }

    private func fit(_ image: UIImage) {
        zoomScale = 1
        imageView.transform = .identity
        imageView.frame = CGRect(origin: .zero, size: image.size)
        contentSize = image.size
        let scale = min(bounds.width / image.size.width, bounds.height / image.size.height)
        minimumZoomScale = scale
        maximumZoomScale = max(scale * 8, 1)
        zoomScale = scale
        centerImage()
    }

    private func centerImage() {
        var frame = imageView.frame
        if frame.size.width < bounds.width {
            frame.origin.x = (bounds.width - frame.size.width) / 2
        } else {
            frame.origin.x = 0
        }
        if frame.size.height < bounds.height {
            frame.origin.y = (bounds.height - frame.size.height) / 2
        } else {
            frame.origin.y = 0
        }
        imageView.frame = frame
    }

    func scrollViewDidZoom(_ scrollView: UIScrollView) {
        centerImage()
    }

    func viewForZooming(in scrollView: UIScrollView) -> UIView? {
        imageView
    }

    @objc private func toggleZoom(_ gesture: UITapGestureRecognizer) {
        if zoomScale > minimumZoomScale * 1.05 {
            setZoomScale(minimumZoomScale, animated: true)
        } else {
            let target = min(maximumZoomScale, minimumZoomScale * 3)
            let point = gesture.location(in: imageView)
            let size = CGSize(width: bounds.width / target, height: bounds.height / target)
            zoom(
                to: CGRect(
                    x: point.x - size.width / 2,
                    y: point.y - size.height / 2,
                    width: size.width,
                    height: size.height
                ),
                animated: true
            )
        }
    }
}
#endif
