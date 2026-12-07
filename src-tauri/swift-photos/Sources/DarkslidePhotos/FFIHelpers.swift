import Foundation

@_cdecl("ds_photos_abi_version")
public func ds_photos_abi_version() -> Int32 {
    return 1
}

@_cdecl("ds_photos_free_bytes")
public func ds_photos_free_bytes(_ ptr: UnsafeMutablePointer<UInt8>?, _ len: Int) {
    _ = len
    ptr?.deallocate()
}

@_cdecl("ds_photos_free_string")
public func ds_photos_free_string(_ ptr: UnsafeMutablePointer<CChar>?) {
    if let ptr = ptr {
        free(ptr)
    }
}

internal func writeError(_ message: String, to outErr: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?) {
    guard let outErr = outErr else { return }
    outErr.pointee = strdup(message)
}

internal func writeBytes(
    _ data: Data,
    to outPtr: UnsafeMutablePointer<UnsafeMutablePointer<UInt8>?>?,
    outLen: UnsafeMutablePointer<Int>?
) {
    guard let outPtr = outPtr, let outLen = outLen else { return }
    let count = data.count
    if count == 0 {
        outPtr.pointee = nil
        outLen.pointee = 0
        return
    }
    let buf = UnsafeMutablePointer<UInt8>.allocate(capacity: count)
    data.copyBytes(to: buf, count: count)
    outPtr.pointee = buf
    outLen.pointee = count
}

internal func writeJSON<T: Encodable>(
    _ value: T,
    to outPtr: UnsafeMutablePointer<UnsafeMutablePointer<UInt8>?>?,
    outLen: UnsafeMutablePointer<Int>?,
    outErr: UnsafeMutablePointer<UnsafeMutablePointer<CChar>?>?
) -> Int32 {
    do {
        let data = try JSONEncoder().encode(value)
        writeBytes(data, to: outPtr, outLen: outLen)
        return 0
    } catch {
        writeError("JSON encode failed: \(error.localizedDescription)", to: outErr)
        return 1
    }
}
