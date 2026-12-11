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

// 以应用级 Context 建立本机存储管理器，不持有界面实例。
class NativeStorage(context: Context) {
    private val context = context.applicationContext
    companion object { private val identityLock = Any(); private val canonicalUuid = Regex("[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}"); private const val MAX_RECORD_BYTES = 4096L }
    // 校验工作区标识后，通过进程内锁和文件锁串行读取或创建本机身份。
    fun identity(workspaceId: String, allowCreate: Boolean, migrateLegacy: Boolean): String = synchronized(identityLock) {
        require(canonicalUuid.matches(workspaceId) && UUID.fromString(workspaceId).toString() == workspaceId)
        val directory = File(privateRoot(), "identities"); requireDirectory(directory)
        RandomAccessFile(File(directory, "$workspaceId.lock"), "rw").use { f -> f.channel.lock().use { getOrCreateIdentity(directory, workspaceId, allowCreate).toString() } }
    }
    // 返回应用不参与系统备份的学程目录，必要时先创建。
    fun privateRoot(): File {
        val root = File(context.noBackupFilesDir, "campus-planner")
        requireDirectory(root)
        return root
    }

    // 确认私有存储目录可用，否则停止读写。
    private fun requireDirectory(directory: File) {
        check(directory.isDirectory || directory.mkdirs()) { "Private directory unavailable" }
    }

    // 先验证并复用已有身份；仅在允许创建时用该工作区自己的密钥重建记录。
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
                    // 最多读取记录大小上限再加一个字节，避免无上限地分配内存。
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
        // 绑定记录缺失或损坏，或密钥丢失，都会使该工作区的写入者身份失效。
        // 只为当前工作区重新生成密钥，其他工作区的身份仍然有效。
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
        // 只有在 AtomicFile 将加密后的身份记录持久化后才返回。
        return response(record, true)
    }

    // 解密身份记录并验证版本、所属工作区、设备标识和绑定长度。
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

    // 生成身份加密所用的附加认证数据，将记录绑定到应用和工作区。
    private fun aad(workspaceId: String) =
        "CPLIDENTITY1/${context.packageName}/$workspaceId".toByteArray(Charsets.UTF_8)

    // 整理身份返回字段，并标明本次是否生成了新身份。
    private fun response(record: JSONObject, rotated: Boolean): JSObject = JSObject()
        .put("workspaceId", record.getString("workspaceId"))
        .put("deviceId", record.getString("deviceId"))
        .put("secureBinding", record.getString("secureBinding"))
        .put("rotated", rotated)
    // 将凭据键映射为哈希文件名，返回私有保险库中的原子文件。
    private fun vaultFile(key: String): AtomicFile {
        require(key.length <= 4096)
        val digest = java.security.MessageDigest.getInstance("SHA-256").digest(key.toByteArray())
        val name = digest.joinToString("") { "%02x".format(it.toInt() and 255) }
        val directory = File(privateRoot(), "vault").also { requireDirectory(it) }
        return AtomicFile(File(directory, "$name.wrapped"))
    }

    // 从 Android Keystore 取出保险库密钥，没有时生成新的 AES 密钥。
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

    // 对限量凭据执行认证加密，再以原子写入替换对应记录。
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
    // 限量读取并验证解密指定凭据，文件不存在时返回空值。
    fun load(key: String): ByteArray? = synchronized(identityLock) {
        val encrypted = try { vaultFile(key).openRead().use { boundedRead(it, 1024 * 1024 + 28) } }
            catch (_: java.io.FileNotFoundException) { return@synchronized null }
        require(encrypted.size >= 28)
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, vaultKey(), GCMParameterSpec(128, encrypted.copyOfRange(0,12)))
        cipher.updateAAD(("CPLVAULT1/" + context.packageName + "/" + key).toByteArray())
        cipher.doFinal(encrypted,12,encrypted.size-12)
    }
    // 在与读写相同的进程内锁下删除指定凭据文件。
    fun remove(key: String) { synchronized(identityLock) { vaultFile(key).delete() } }
    // 读取整个输入流，累计字节数超过上限时立即终止。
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
