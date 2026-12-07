import AppKit
import CoreGraphics
import Foundation
import Photos

public typealias DsProgressCb = @convention(c) (Double, UnsafeMutableRawPointer?) -> Void

private let darkslideAdjustmentFormatId = "app.darkslide.edit"
private let darkslideAdjustmentFormatVersion = "1"

private struct RawPhotosAssetDTO: Encodable {
    let asset_id: String
    let filename: String
    let created_at: Int64
    let width: UInt32
    let height: UInt32
    let is_live_photo: Bool
}

private struct EditingInputDTO: Encodable {
    let source_url: String
    let external_edit: Bool
    let is_live_photo: Bool
}

private struct DarkslideAdjustmentMarker: Encodable {
    let v: Int
    let id: String
}

/// Thread-safe coordinator holding active PhotoKit request IDs and retained
/// `PHContentEditingInput` objects (required by `PHContentEditingOutput(contentEditingInput:)`).
private final class PhotosState {
    static let shared = PhotosState()

    private let lock = NSLock()
    let imageManager = PHCachingImageManager()
    private var thumbnailRequests: [String: PHImageRequestID] = [:]
    private var editingInputRequests: [String: (PHAsset, PHContentEditingInputRequestID)] = [:]
    private var retainedInputs: [String: PHContentEditingInput] = [:]

    func setThumbnailRequest(_ id: PHImageRequestID, for assetId: String) {
        lock.lock()
        let prev = thumbnailRequests.updateValue(id, forKey: assetId)
        lock.unlock()
        if let prev = prev, prev != id {
            imageManager.cancelImageRequest(prev)
        }
    }

    func clearThumbnailRequest(for assetId: String, matching id: PHImageRequestID) {
        lock.lock()
        if thumbnailRequests[assetId] == id {
            thumbnailRequests.removeValue(forKey: assetId)
        }
        lock.unlock()
    }

    func cancelThumbnail(for assetId: String) {
        lock.lock()
        let req = thumbnailRequests.removeValue(forKey: assetId)
        lock.unlock()
        if let req = req {
            imageManager.cancelImageRequest(req)
        }
    }

    func setEditingInputRequest(_ reqId: PHContentEditingInputRequestID, asset: PHAsset, for assetId: String) {
        lock.lock()
        let prev = editingInputRequests.updateValue((asset, reqId), forKey: assetId)
        lock.unlock()
        if let (prevAsset, prevReq) = prev, prevReq != reqId {
            prevAsset.cancelContentEditingInputRequest(prevReq)
        }
    }

    func clearEditingInputRequest(for assetId: String, matching reqId: PHContentEditingInputRequestID) {
        lock.lock()
        if let (_, existing) = editingInputRequests[assetId], existing == reqId {
            editingInputRequests.removeValue(forKey: assetId)
        }
        lock.unlock()
    }

    func cancelEditingInput(for assetId: String) {
        lock.lock()
        let prev = editingInputRequests.removeValue(forKey: assetId)
        lock.unlock()
        if let (asset, reqId) = prev {
            asset.cancelContentEditingInputRequest(reqId)
        }
    }

    func retainInput(_ input: PHContentEditingInput, for assetId: String) {
        lock.lock()
        retainedInputs[assetId] = input
        lock.unlock()
    }

    func takeRetainedInput(for assetId: String) -> PHContentEditingInput? {
        lock.lock()
        let input = retainedInputs.removeValue(forKey: assetId)
        lock.unlock()
        return input
    }

    func releaseAllInputs() {
        lock.lock()
        retainedInputs.removeAll()
        let pendingThumbs = thumbnailRequests.values
        thumbnailRequests.removeAll()
        let pendingEdits = editingInputRequests.values
        editingInputRequests.removeAll()
        lock.unlock()

        for req in pendingThumbs {
            imageManager.cancelImageRequest(req)
        }
        for (asset, reqId) in pendingEdits {
            asset.cancelContentEditingInputRequest(reqId)
        }
    }
}

private func mapAuthStatus(_ status: PHAuthorizationStatus) -> Int32 {
    switch status {
    case .notDetermined: return 0
    case .restricted: return 1
    case .denied: return 2
    case .authorized: return 3
    case .limited: return 4
    @unknown default: return 2
    }
}

private func fetchAsset(by assetId: String) -> PHAsset? {
    let result = PHAsset.fetchAssets(withLocalIdentifiers: [assetId], options: nil)
    return result.firstObject
}

private struct BridgeError: Error {
    let message: String
}

private func requestEditingInputSync(
    asset: PHAsset,
    assetId: String,
    progressCb: DsProgressCb?,
    progressCtx: UnsafeMutableRawPointer?
) -> Result<(PHContentEditingInput, Bool), BridgeError> {
    let options = PHContentEditingInputRequestOptions()
    options.isNetworkAccessAllowed = true

    let sawExternalAdjustment = NSLock()
    var externalEditDetected = false

    options.canHandleAdjustmentData = { data in
        let isDarkslide =
            data.formatIdentifier == darkslideAdjustmentFormatId &&
            data.formatVersion == darkslideAdjustmentFormatVersion
        if !isDarkslide {
            sawExternalAdjustment.lock()
            externalEditDetected = true
            sawExternalAdjustment.unlock()
        }
        return isDarkslide
    }

    if let cb = progressCb {
        options.progressHandler = { progress, _ in
            cb(progress, progressCtx)
        }
    }

    let sem = DispatchSemaphore(value: 0)
    var outInput: PHContentEditingInput?
    var outErrMsg: String?

    var reqId: PHContentEditingInputRequestID = 0
    reqId = asset.requestContentEditingInput(with: options) { input, info in
        if let cancelled = info[PHContentEditingInputCancelledKey] as? Bool, cancelled {
            outErrMsg = "cancelled"
        } else if let err = info[PHContentEditingInputErrorKey] as? NSError {
            outErrMsg = err.localizedDescription
        } else if let input = input {
            outInput = input
        } else {
            outErrMsg = "Photos did not return an editing input for asset"
        }
        sem.signal()
    }

    PhotosState.shared.setEditingInputRequest(reqId, asset: asset, for: assetId)
    sem.wait()
    PhotosState.shared.clearEditingInputRequest(for: assetId, matching: reqId)

    if let err = outErrMsg {
        return .failure(BridgeError(message: err))
    }
    guard let input = outInput else {
        return .failure(BridgeError(message: "missing editing input"))
    }
    sawExternalAdjustment.lock()
    let ext = externalEditDetected
    sawExternalAdjustment.unlock()
    return .success((input, ext))
}

private func renderNSImageToRGBA(_ image: NSImage) -> (UInt32, UInt32, Data)? {
    var rect = CGRect(origin: .zero, size: image.size)
    guard let cgImage = image.cgImage(forProposedRect: &rect, context: nil, hints: nil) else {
        return nil
    }
    let width = cgImage.width
    let height = cgImage.height
    guard width > 0, height > 0 else { return nil }

    let bytesPerRow = width * 4
    var data = Data(count: bytesPerRow * height)
    let ok = data.withUnsafeMutableBytes { rawBuf -> Bool in
        guard let base = rawBuf.baseAddress else { return false }
        let colorSpace = CGColorSpaceCreateDeviceRGB()
        let bitmapInfo = CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
        guard let ctx = CGContext(
            data: base,
            width: width,
            height: height,
            bitsPerComponent: 8,
            bytesPerRow: bytesPerRow,
            space: colorSpace,
            bitmapInfo: bitmapInfo
        ) else {
            return false
        }
        ctx.draw(cgImage, in: CGRect(x: 0, y: 0, width: width, height: height))
        return true
    }
    if !ok { return nil }
    return (UInt32(width), UInt32(height), data)
}

// MARK: - C-ABI Entry Points

@_cdecl("ds_photos_auth_status")
public func ds_photos_auth_status() -> Int32 {
    return mapAuthStatus(PHPhotoLibrary.authorizationStatus(for: .readWrite))
}

@_cdecl("ds_photos_request_auth")
public func ds_photos_request_auth() -> Int32 {
    let sem = DispatchSemaphore(value: 0)
    var status: PHAuthorizationStatus = .denied
    PHPhotoLibrary.requestAuthorization(for: .readWrite) { result in
        status = result
        sem.signal()
    }
    sem.wait()
    return mapAuthStatus(status)
}

@_cdecl("ds_photos_list_all_assets")
public func ds_photos_list_all_assets(
    _ outPtr: UnsafeMutablePointer<UnsafeMutablePointer<UInt8>?>?,
    _ outLen: UnsafeMutablePointer<Int>?,
    _ outErr: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?
) -> Int32 {
    let status = PHPhotoLibrary.authorizationStatus(for: .readWrite)
    guard status == .authorized || status == .limited else {
        writeError("Apple Photos access not authorized", to: outErr)
        return 1
    }

    let fetchOptions = PHFetchOptions()
    fetchOptions.sortDescriptors = [NSSortDescriptor(key: "creationDate", ascending: false)]
    let assets = PHAsset.fetchAssets(with: .image, options: fetchOptions)

    var items: [RawPhotosAssetDTO] = []
    items.reserveCapacity(assets.count)

    assets.enumerateObjects { asset, _, _ in
        let filename = (asset.value(forKey: "filename") as? String)
            ?? PHAssetResource.assetResources(for: asset).first?.originalFilename
            ?? "\(asset.localIdentifier).jpg"
        let createdAt = Int64(asset.creationDate?.timeIntervalSince1970 ?? 0)
        items.append(RawPhotosAssetDTO(
            asset_id: asset.localIdentifier,
            filename: filename,
            created_at: createdAt,
            width: UInt32(max(0, asset.pixelWidth)),
            height: UInt32(max(0, asset.pixelHeight)),
            is_live_photo: asset.mediaSubtypes.contains(.photoLive)
        ))
    }

    return writeJSON(items, to: outPtr, outLen: outLen, outErr: outErr)
}

@_cdecl("ds_photos_fetch_thumbnail")
public func ds_photos_fetch_thumbnail(
    _ assetIdPtr: UnsafePointer<CChar>?,
    _ maxDim: Int32,
    _ outWidth: UnsafeMutablePointer<UInt32>?,
    _ outHeight: UnsafeMutablePointer<UInt32>?,
    _ outPtr: UnsafeMutablePointer<UnsafeMutablePointer<UInt8>?>?,
    _ outLen: UnsafeMutablePointer<Int>?,
    _ outErr: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?
) -> Int32 {
    guard let assetIdPtr = assetIdPtr else {
        writeError("null asset_id", to: outErr)
        return 1
    }
    let assetId = String(cString: assetIdPtr)
    guard let asset = fetchAsset(by: assetId) else {
        writeError("Photos asset not found: \(assetId)", to: outErr)
        return 1
    }

    let dim = CGFloat(max(32, maxDim))
    let targetSize = CGSize(width: dim, height: dim)
    let options = PHImageRequestOptions()
    options.deliveryMode = .highQualityFormat
    options.resizeMode = .fast
    options.isNetworkAccessAllowed = true
    options.isSynchronous = false

    let sem = DispatchSemaphore(value: 0)
    var rendered: (UInt32, UInt32, Data)?
    var errMsg: String?

    var reqId: PHImageRequestID = PHInvalidImageRequestID
    reqId = PhotosState.shared.imageManager.requestImage(
        for: asset,
        targetSize: targetSize,
        contentMode: .aspectFit,
        options: options
    ) { image, info in
        let isDegraded = (info?[PHImageResultIsDegradedKey] as? Bool) ?? false
        let isCancelled = (info?[PHImageCancelledKey] as? Bool) ?? false
        if isCancelled {
            errMsg = "cancelled"
            sem.signal()
            return
        }
        if isDegraded {
            return
        }
        if let err = info?[PHImageErrorKey] as? NSError {
            errMsg = err.localizedDescription
        } else if let img = image {
            rendered = renderNSImageToRGBA(img)
            if rendered == nil {
                errMsg = "failed to rasterize Photos thumbnail"
            }
        } else {
            errMsg = "Photos thumbnail unavailable"
        }
        sem.signal()
    }

    PhotosState.shared.setThumbnailRequest(reqId, for: assetId)
    sem.wait()
    PhotosState.shared.clearThumbnailRequest(for: assetId, matching: reqId)

    if let err = errMsg {
        writeError(err, to: outErr)
        return 1
    }
    guard let (w, h, data) = rendered else {
        writeError("empty thumbnail result", to: outErr)
        return 1
    }

    outWidth?.pointee = w
    outHeight?.pointee = h
    writeBytes(data, to: outPtr, outLen: outLen)
    return 0
}

@_cdecl("ds_photos_cancel_thumbnail")
public func ds_photos_cancel_thumbnail(_ assetIdPtr: UnsafePointer<CChar>?) {
    guard let assetIdPtr = assetIdPtr else { return }
    PhotosState.shared.cancelThumbnail(for: String(cString: assetIdPtr))
}

@_cdecl("ds_photos_acquire_editing_input")
public func ds_photos_acquire_editing_input(
    _ assetIdPtr: UnsafePointer<CChar>?,
    _ progressCb: DsProgressCb?,
    _ progressCtx: UnsafeMutableRawPointer?,
    _ outPtr: UnsafeMutablePointer<UnsafeMutablePointer<UInt8>?>?,
    _ outLen: UnsafeMutablePointer<Int>?,
    _ outErr: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?
) -> Int32 {
    guard let assetIdPtr = assetIdPtr else {
        writeError("null asset_id", to: outErr)
        return 1
    }
    let assetId = String(cString: assetIdPtr)
    guard let asset = fetchAsset(by: assetId) else {
        writeError("Photos asset not found: \(assetId)", to: outErr)
        return 1
    }

    switch requestEditingInputSync(
        asset: asset,
        assetId: assetId,
        progressCb: progressCb,
        progressCtx: progressCtx
    ) {
    case .failure(let err):
        writeError(err.message, to: outErr)
        return 1
    case .success(let (input, externalEdit)):
        guard let url = input.fullSizeImageURL else {
            writeError("editing input missing fullSizeImageURL", to: outErr)
            return 1
        }
        PhotosState.shared.retainInput(input, for: assetId)
        let dto = EditingInputDTO(
            source_url: url.path,
            external_edit: externalEdit,
            is_live_photo: asset.mediaSubtypes.contains(.photoLive)
        )
        return writeJSON(dto, to: outPtr, outLen: outLen, outErr: outErr)
    }
}

@_cdecl("ds_photos_cancel_editing_input")
public func ds_photos_cancel_editing_input(_ assetIdPtr: UnsafePointer<CChar>?) {
    guard let assetIdPtr = assetIdPtr else { return }
    PhotosState.shared.cancelEditingInput(for: String(cString: assetIdPtr))
}

@_cdecl("ds_photos_release_editing_inputs")
public func ds_photos_release_editing_inputs() {
    PhotosState.shared.releaseAllInputs()
}

@_cdecl("ds_photos_commit_edit")
public func ds_photos_commit_edit(
    _ assetIdPtr: UnsafePointer<CChar>?,
    _ renderedJpegPathPtr: UnsafePointer<CChar>?,
    _ darkslideUuidPtr: UnsafePointer<CChar>?,
    _ outErr: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?
) -> Int32 {
    guard let assetIdPtr = assetIdPtr,
          let renderedJpegPathPtr = renderedJpegPathPtr,
          let darkslideUuidPtr = darkslideUuidPtr else {
        writeError("null parameter to ds_photos_commit_edit", to: outErr)
        return 1
    }

    let assetId = String(cString: assetIdPtr)
    let renderedPath = String(cString: renderedJpegPathPtr)
    let darkslideUuid = String(cString: darkslideUuidPtr)

    guard let asset = fetchAsset(by: assetId) else {
        writeError("Photos asset not found: \(assetId)", to: outErr)
        return 1
    }

    // Consume retained PHContentEditingInput if present; otherwise lazily acquire a fresh
    // input (handles repeat saves on the same photo and Save All on unacquired assets).
    let contentInput: PHContentEditingInput
    if let retained = PhotosState.shared.takeRetainedInput(for: assetId) {
        contentInput = retained
    } else {
        switch requestEditingInputSync(asset: asset, assetId: assetId, progressCb: nil, progressCtx: nil) {
        case .failure(let err):
            writeError("failed to acquire editing input for commit: \(err.message)", to: outErr)
            return 1
        case .success(let (fresh, _)):
            contentInput = fresh
        }
    }

    let output = PHContentEditingOutput(contentEditingInput: contentInput)
    let destURL = output.renderedContentURL
    let srcURL = URL(fileURLWithPath: renderedPath)

    do {
        if FileManager.default.fileExists(atPath: destURL.path) {
            try FileManager.default.removeItem(at: destURL)
        }
        try FileManager.default.copyItem(at: srcURL, to: destURL)
    } catch {
        writeError("failed to stage rendered JPEG for Photos: \(error.localizedDescription)", to: outErr)
        return 1
    }

    do {
        let markerData = try JSONEncoder().encode(DarkslideAdjustmentMarker(v: 1, id: darkslideUuid))
        output.adjustmentData = PHAdjustmentData(
            formatIdentifier: darkslideAdjustmentFormatId,
            formatVersion: darkslideAdjustmentFormatVersion,
            data: markerData
        )
    } catch {
        writeError("failed to encode adjustment marker: \(error.localizedDescription)", to: outErr)
        return 1
    }

    let sem = DispatchSemaphore(value: 0)
    var commitErr: String?
    PHPhotoLibrary.shared().performChanges({
        let request = PHAssetChangeRequest(for: asset)
        request.contentEditingOutput = output
    }, completionHandler: { success, error in
        if !success {
            commitErr = error?.localizedDescription ?? "PHPhotoLibrary performChanges failed"
        }
        sem.signal()
    })
    sem.wait()

    if let err = commitErr {
        writeError(err, to: outErr)
        return 1
    }
    return 0
}
