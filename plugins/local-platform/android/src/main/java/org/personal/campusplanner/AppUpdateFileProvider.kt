// 更新 APK 的独立文件提供器，避免与应用普通分享的 provider 身份合并。
// 仅允许只读打开，再委托 FileProvider 执行 URI 到文件的受限映射。
package org.personal.campusplanner

import android.net.Uri
import android.os.ParcelFileDescriptor
import androidx.core.content.FileProvider
import java.io.FileNotFoundException

/** Separate provider identity prevents merging with the application's sharing provider. */
class AppUpdateFileProvider : FileProvider() {
    override fun openFile(uri: Uri, mode: String): ParcelFileDescriptor? {
        if (mode != "r") throw FileNotFoundException("Read-only update package")
        return super.openFile(uri, mode)
    }
}
