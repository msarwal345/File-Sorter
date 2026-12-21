package com.filesorter.app

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.DocumentsContract
import android.provider.Settings
import androidx.activity.result.ActivityResult
import app.tauri.PermissionState
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

/**
 * Lets the user pick a folder on the device and grants the app file access to it,
 * so the Rust engine can scan and move files there with normal file APIs.
 *
 * Android 11+: "All files access" (MANAGE_EXTERNAL_STORAGE), granted in system settings.
 * Android 7-10: the WRITE_EXTERNAL_STORAGE runtime permission.
 * Called from Rust (src-tauri/src/android.rs), not from JavaScript.
 */
@TauriPlugin(
  permissions = [
    Permission(strings = [Manifest.permission.WRITE_EXTERNAL_STORAGE, Manifest.permission.READ_EXTERNAL_STORAGE], alias = "storage")
  ]
)
class FolderPickerPlugin(private val activity: Activity) : Plugin(activity) {

  private fun hasAccess(): Boolean =
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
      Environment.isExternalStorageManager()
    } else {
      getPermissionState("storage") == PermissionState.GRANTED
    }

  private fun resolveAccess(invoke: Invoke) {
    val ret = JSObject()
    ret.put("granted", hasAccess())
    invoke.resolve(ret)
  }

  /** Resolves { granted } after asking the user if needed. */
  @Command
  fun ensureAccess(invoke: Invoke) {
    if (hasAccess()) return resolveAccess(invoke)
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
      val intent = try {
        Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, Uri.parse("package:${activity.packageName}"))
      } catch (e: Exception) {
        Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION)
      }
      startActivityForResult(invoke, intent, "accessResult")
    } else {
      requestPermissionForAlias("storage", invoke, "storagePermissionResult")
    }
  }

  @ActivityCallback
  fun accessResult(invoke: Invoke, result: ActivityResult) = resolveAccess(invoke)

  @PermissionCallback
  fun storagePermissionResult(invoke: Invoke) = resolveAccess(invoke)

  /** Opens the system folder picker. Resolves { path } or rejects. */
  @Command
  fun pickFolder(invoke: Invoke) {
    val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE)
    startActivityForResult(invoke, intent, "folderResult")
  }

  @ActivityCallback
  fun folderResult(invoke: Invoke, result: ActivityResult) {
    if (result.resultCode != Activity.RESULT_OK) return invoke.reject("cancelled")
    val uri = result.data?.data ?: return invoke.reject("No folder was returned")
    val path = treeUriToPath(uri)
      ?: return invoke.reject("That location is not a folder on this device's storage (for example a cloud drive). Pick a folder on the phone or SD card.")
    val ret = JSObject()
    ret.put("path", path)
    invoke.resolve(ret)
  }

  /** content://com.android.externalstorage.documents/tree/primary:Download -> /storage/emulated/0/Download */
  private fun treeUriToPath(uri: Uri): String? {
    val docId = try { DocumentsContract.getTreeDocumentId(uri) } catch (e: Exception) { return null }
    return when (uri.authority) {
      "com.android.externalstorage.documents" -> {
        val volume = docId.substringBefore(':')
        val rel = docId.substringAfter(':', "").trim('/')
        val base = when (volume) {
          "primary" -> Environment.getExternalStorageDirectory().absolutePath
          "home" -> Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOCUMENTS).absolutePath
          else -> "/storage/$volume"
        }
        if (rel.isEmpty()) base else "$base/$rel"
      }
      "com.android.providers.downloads.documents" ->
        if (docId.startsWith("raw:")) docId.removePrefix("raw:")
        else Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS).absolutePath
      else -> null
    }
  }
}
