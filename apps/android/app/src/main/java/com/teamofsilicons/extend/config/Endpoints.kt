package com.teamofsilicons.extend.config

import com.teamofsilicons.extend.BuildConfig
import java.net.URI

/**
 * Every teamofsilicons.com address the app uses, in one place. `backend.extend` is Extend's
 * backend, which the app connects to; `extend` is its website, which the app only names.
 */
object Endpoints {
    private const val BACKEND = "https://backend.extend.teamofsilicons.com"
    private const val WEBSITE_NAME = "extend.teamofsilicons.com"

    /**
     * The backend address a 1.2 install was given. Never called: it only finds the installs that
     * saved it, whose pairs carry on at the address Extend has now.
     */
    private const val BACKEND_BEFORE = "https://api.extend.teamofsilicons.com"

    /** The backend, unless the Carbon chose another in Developer settings. A debug build can have its own. */
    val DEFAULT_BACKEND: String = BuildConfig.SERVICE_URL_OVERRIDE.ifEmpty { BACKEND }.trimEnd('/')

    /** What a saved backend address means now; null (none saved) is the default. */
    fun backend(saved: String?): String {
        val url = saved?.trim()?.trimEnd('/').orEmpty()
        return if (url.isEmpty() || url == BACKEND_BEFORE) DEFAULT_BACKEND else url
    }

    /** The website as the app's texts name it. Another Extend's website isn't known here. */
    fun website(backend: String): String = if (backend == BACKEND) WEBSITE_NAME else "your Extend website"

    /** Https, or http to this device and, from an emulator, to the computer it runs on. */
    fun isUsable(url: String): Boolean {
        val uri = runCatching { URI(url) }.getOrNull() ?: return false
        if (uri.host.isNullOrEmpty() || uri.userInfo != null) return false
        return uri.scheme == "https" || (uri.scheme == "http" && uri.host in LOCAL_HOSTS)
    }

    /** The hosts `res/xml/network_security_config.xml` allows plain http to. */
    private val LOCAL_HOSTS = setOf("localhost", "127.0.0.1", "10.0.2.2")
}
