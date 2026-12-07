// 管理 Android 不参与备份的应用私有目录、工作区身份与加密凭据。
// 使用进程内和文件锁串行化身份操作，以 Keystore、认证加密及原子文件保护持久记录。
package org.personal.campusplanner

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.AtomicFile
import android.util.Base64
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.JSObject
import app.tauri.plugin.Invoke
import app.tauri.plugin.Plugin
import org.json.JSONObject
import java.io.File
import java.io.RandomAccessFile
import java.security.GeneralSecurityException
import java.security.KeyStore
import java.security.SecureRandom
import java.util.UUID
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

class NativeStorage(context: Context) {
    private val context = context.applicationContext
    companion object { private val identityLock = Any(); private val canonicalUuid = Regex("[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}"); private const val MAX_RECORD_BYTES = 4096L }
    fun identity(workspaceId: String, allowCreate: Boolean, migrateLegacy: Boolean): String = synchronized(identityLock) {
        require(canonicalUuid.matches(workspaceId) && UUID.fromString(workspaceId).toString() == workspaceId)
        val directory = File(privateRoot(), "identities"); requireDirectory(directory)
        RandomAccessFile(File(directory, "$workspaceId.lock"), "rw").use { f -> f.channel.lock().use { getOrCreateIdentity(directory, workspaceId, allowCreate).toString() } }
    }
    fun privateRoot(): File {
        val root = File(context.noBackupFilesDir, "campus-planner")
        requireDirectory(root)
        return root
    }

    private fun requireDirectory(directory: File) {
        check(directory.isDirectory || directory.mkdirs()) { "Private directory unavailable" }
    }

    private fun getOrCreateIdentity(directory: File, workspaceId: String, allowCreate: Boolean): JSObject {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        val alias = "org.personal.campusplanner.identity.v1.$workspaceId"
        val file = AtomicFile(File(directory, "$workspaceId.identity"))
        val existingKey = try {
            store.getKey(alias, null) as? SecretKey
        } catch (_: java.security.UnrecoverableKeyException) {
            null
        }
        if (existingKey != null) {
            val record = try {
                file.openRead().use { stream ->
                    // Read at most the bounded record plus one byte; no unbounded allocation.
                    val bytes = ByteArray(MAX_RECORD_BYTES.toInt() + 1)
                    var count = 0
                    while (count < bytes.size) {
                        val read = stream.read(bytes, count, bytes.size - count)
                        if (read < 0) break
                        count += read
                    }
                    if (count > MAX_RECORD_BYTES) null
                    else decode(bytes.copyOf(count), existingKey, workspaceId)
                }
            } catch (_: java.io.FileNotFoundException) {
                null
            } catch (_: GeneralSecurityException) {
                null
            } catch (_: org.json.JSONException) {
                null
            } catch (_: IllegalArgumentException) {
                null
            }
            if (record != null) return response(record, false)
        }

        check(allowCreate) { "SECURE_IDENTITY_UNAVAILABLE" }
        // Missing/corrupt binding or lost key invalidates this workspace's writer identity.
        // Recreate only this workspace key; other workspace identities remain valid.
        if (store.containsAlias(alias)) store.deleteEntry(alias)
        val key = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").run {
            init(KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setRandomizedEncryptionRequired(true)
                .setKeySize(256)
                .build())
            generateKey()
        }
        val secret = ByteArray(32).also { SecureRandom().nextBytes(it) }
        val record = JSONObject()
            .put("format", 1)
            .put("workspaceId", workspaceId)
            .put("deviceId", UUID.randomUUID().toString())
            .put("secureBinding", Base64.encodeToString(secret, Base64.NO_WRAP))
        secret.fill(0)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, key)
        cipher.updateAAD(aad(workspaceId))
        val plaintext = record.toString().toByteArray(Charsets.UTF_8)
        val ciphertext = try { cipher.doFinal(plaintext) } finally { plaintext.fill(0) }
        val envelope = JSONObject()
            .put("format", 1)
            .put("nonceB64", Base64.encodeToString(cipher.iv, Base64.NO_WRAP))
            .put("ciphertextB64", Base64.encodeToString(ciphertext, Base64.NO_WRAP))
            .toString().toByteArray(Charsets.UTF_8)
        val stream = file.startWrite()
        try {
            stream.write(envelope)
            file.finishWrite(stream)
        } catch (error: Exception) {
            file.failWrite(stream)
            throw error
        }
        // Only return after encrypted identity is durably committed by AtomicFile.
        return response(record, true)
    }

    private fun decode(bytes: ByteArray, key: SecretKey, workspaceId: String): JSONObject? {
        val envelope = JSONObject(String(bytes, Charsets.UTF_8))
        if (envelope.getInt("format") != 1) return null
        val nonce = Base64.decode(envelope.getString("nonceB64"), Base64.NO_WRAP)
        val ciphertext = Base64.decode(envelope.getString("ciphertextB64"), Base64.NO_WRAP)
        if (nonce.size != 12 || ciphertext.size < 16) return null
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, key, GCMParameterSpec(128, nonce))
        cipher.updateAAD(aad(workspaceId))
        val plaintext = cipher.doFinal(ciphertext)
        val record = try { JSONObject(String(plaintext, Charsets.UTF_8)) } finally { plaintext.fill(0) }
        if (record.getInt("format") != 1 || record.getString("workspaceId") != workspaceId) return null
        val deviceId = record.getString("deviceId")
        if (!canonicalUuid.matches(deviceId) || UUID.fromString(deviceId).toString() != deviceId) return null
        val binding = Base64.decode(record.getString("secureBinding"), Base64.NO_WRAP)
        val valid = binding.size == 32
        binding.fill(0)
        return if (valid) record else null
    }

    private fun aad(workspaceId: String) =
        "CPLIDENTITY1/${context.packageName}/$workspaceId".toByteArray(Charsets.UTF_8)

    private fun response(record: JSONObject, rotated: Boolean): JSObject = JSObject()
        .put("workspaceId", record.getString("workspaceId"))
        .put("deviceId", record.getString("deviceId"))
        .put("secureBinding", record.getString("secureBinding"))
        .put("rotated", rotated)
    private fun vaultFile(key: String): AtomicFile {
        require(key.length <= 4096)
        val digest = java.security.MessageDigest.getInstance("SHA-256").digest(key.toByteArray())
        val name = digest.joinToString("") { "%02x".format(it.toInt() and 255) }
        val directory = File(privateRoot(), "vault").also { requireDirectory(it) }
        return AtomicFile(File(directory, "$name.wrapped"))
    }

    private fun vaultKey(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        val alias = "org.personal.campusplanner.vault.v1"
        (store.getKey(alias, null) as? SecretKey)?.let { return it }
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").run {
            init(KeyGenParameterSpec.Builder(alias, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setRandomizedEncryptionRequired(true).setKeySize(256).build())
            generateKey()
        }
    }

    fun store(key: String, bytes: ByteArray) = synchronized(identityLock) {
        require(bytes.size <= 1024 * 1024)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, vaultKey())
        cipher.updateAAD(("CPLVAULT1/" + context.packageName + "/" + key).toByteArray())
        val encrypted = cipher.doFinal(bytes)
        val file = vaultFile(key); val stream = file.startWrite()
        try { stream.write(cipher.iv); stream.write(encrypted); file.finishWrite(stream) }
        catch (error: Exception) { file.failWrite(stream); throw error }
    }
    fun load(key: String): ByteArray? = synchronized(identityLock) {
        val encrypted = try { vaultFile(key).openRead().use { boundedRead(it, 1024 * 1024 + 28) } }
            catch (_: java.io.FileNotFoundException) { return@synchronized null }
        require(encrypted.size >= 28)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, vaultKey(), GCMParameterSpec(128, encrypted.copyOfRange(0,12)))
        cipher.updateAAD(("CPLVAULT1/" + context.packageName + "/" + key).toByteArray())
        cipher.doFinal(encrypted,12,encrypted.size-12)
    }
    fun remove(key: String) { synchronized(identityLock) { vaultFile(key).delete() } }
    private fun boundedRead(input: java.io.InputStream, maximum: Int): ByteArray {
        val output = java.io.ByteArrayOutputStream()
        val buffer = ByteArray(32768)
        var total = 0
        while (true) {
            val count = input.read(buffer)
            if (count < 0) break
            total += count
            require(total <= maximum)
            output.write(buffer, 0, count)
        }
        return output.toByteArray()
    }

}
