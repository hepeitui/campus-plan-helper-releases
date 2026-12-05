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
