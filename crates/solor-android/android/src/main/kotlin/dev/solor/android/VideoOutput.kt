package dev.solor.android

import android.graphics.SurfaceTexture
import android.opengl.EGL14 as EGL
import android.opengl.EGLConfig
import android.opengl.GLES11Ext
import android.opengl.GLES20 as GL
import android.os.Handler
import android.view.Surface
import java.nio.ByteBuffer
import java.nio.ByteOrder

/** Reads a decoder surface into top-to-bottom RGBA rows on the playback Looper. */
internal class VideoOutput : AutoCloseable {
    var surface: Surface? = null
        private set
    private var display = EGL.EGL_NO_DISPLAY
    private var context = EGL.EGL_NO_CONTEXT
    private var pbuffer = EGL.EGL_NO_SURFACE
    private var texture: SurfaceTexture? = null
    private var target = 0
    private var framebuffer = 0
    private var program = 0
    private var sizeLimit = 0
    private var width = 0
    private var height = 0
    private var readback: ByteBuffer? = null
    private var pixels: ByteArray? = null
    private var transform = 0
    private val matrix = FloatArray(16)
    private val vertices = ByteBuffer.allocateDirect(16 * Float.SIZE_BYTES)
        .order(ByteOrder.nativeOrder()).asFloatBuffer().apply {
            put(floatArrayOf(-1f, -1f, 0f, 1f, 1f, -1f, 1f, 1f, -1f, 1f, 0f, 0f, 1f, 1f, 1f, 0f))
            rewind()
        }

    fun open(handler: Handler, frameAvailable: () -> Unit) {
        display = EGL.eglGetDisplay(EGL.EGL_DEFAULT_DISPLAY)
        check(display != EGL.EGL_NO_DISPLAY && EGL.eglInitialize(display, null, 0, null, 0))
        val configs = arrayOfNulls<EGLConfig>(1)
        val count = IntArray(1)
        val format = intArrayOf(
            EGL.EGL_RENDERABLE_TYPE, EGL.EGL_OPENGL_ES2_BIT,
            EGL.EGL_SURFACE_TYPE, EGL.EGL_PBUFFER_BIT,
            EGL.EGL_RED_SIZE, 8, EGL.EGL_GREEN_SIZE, 8, EGL.EGL_BLUE_SIZE, 8, EGL.EGL_ALPHA_SIZE, 8,
            EGL.EGL_NONE,
        )
        check(EGL.eglChooseConfig(display, format, 0, configs, 0, 1, count, 0) && count[0] > 0)
        val config = checkNotNull(configs[0])
        context = EGL.eglCreateContext(display, config, EGL.EGL_NO_CONTEXT,
            intArrayOf(EGL.EGL_CONTEXT_CLIENT_VERSION, 2, EGL.EGL_NONE), 0)
        check(context != EGL.EGL_NO_CONTEXT)
        pbuffer = EGL.eglCreatePbufferSurface(display, config,
            intArrayOf(EGL.EGL_WIDTH, 1, EGL.EGL_HEIGHT, 1, EGL.EGL_NONE), 0)
        check(pbuffer != EGL.EGL_NO_SURFACE && EGL.eglMakeCurrent(display, pbuffer, pbuffer, context))
        val names = IntArray(2)
        GL.glGetIntegerv(GL.GL_MAX_TEXTURE_SIZE, names, 0)
        sizeLimit = names[0]
        GL.glGenTextures(2, names, 0)
        val external = names[0]
        target = names[1]
        GL.glBindTexture(GLES11Ext.GL_TEXTURE_EXTERNAL_OES, external)
        textureParameters(GLES11Ext.GL_TEXTURE_EXTERNAL_OES)
        GL.glGenFramebuffers(1, names, 0)
        framebuffer = names[0]
        program = createProgram()
        GL.glUseProgram(program)
        transform = GL.glGetUniformLocation(program, "transform")
        GL.glUniform1i(GL.glGetUniformLocation(program, "image"), 0)
        attribute("position", 0)
        attribute("uv", 2)
        checkGl()
        val source = SurfaceTexture(external)
        texture = source
        surface = Surface(source)
        var frameQueued = false
        val readLatest = Runnable {
            frameQueued = false
            frameAvailable()
        }
        source.setOnFrameAvailableListener({
            if (!frameQueued) {
                frameQueued = true
                handler.post(readLatest)
            }
        }, handler)
    }

    fun readFrame(width: Int, height: Int, publish: Boolean): ByteArray? {
        val source = texture ?: return null
        source.updateTexImage()
        if (!publish || width <= 0 || height <= 0) return null
        if (width != this.width || height != this.height) {
            resize(width, height)
        }
        source.getTransformMatrix(matrix)
        GL.glUniformMatrix4fv(transform, 1, false, matrix, 0)
        GL.glDrawArrays(GL.GL_TRIANGLE_STRIP, 0, 4)
        val buffer = checkNotNull(readback)
        buffer.clear()
        GL.glReadPixels(0, 0, width, height, GL.GL_RGBA, GL.GL_UNSIGNED_BYTE, buffer)
        checkGl()
        return checkNotNull(pixels).also { buffer.get(it) }
    }

    private fun resize(width: Int, height: Int) {
        check(width <= sizeLimit && height <= sizeLimit) { "Video exceeds GL texture dimensions" }
        val bytes = width.toLong() * height * 4
        check(bytes <= Int.MAX_VALUE) { "Video exceeds the Android frame buffer size" }
        GL.glBindTexture(GL.GL_TEXTURE_2D, target)
        textureParameters(GL.GL_TEXTURE_2D)
        GL.glTexImage2D(GL.GL_TEXTURE_2D, 0, GL.GL_RGBA, width, height, 0, GL.GL_RGBA, GL.GL_UNSIGNED_BYTE, null)
        GL.glBindFramebuffer(GL.GL_FRAMEBUFFER, framebuffer)
        GL.glFramebufferTexture2D(GL.GL_FRAMEBUFFER, GL.GL_COLOR_ATTACHMENT0, GL.GL_TEXTURE_2D, target, 0)
        check(GL.glCheckFramebufferStatus(GL.GL_FRAMEBUFFER) == GL.GL_FRAMEBUFFER_COMPLETE)
        GL.glViewport(0, 0, width, height)
        val size = bytes.toInt()
        readback = ByteBuffer.allocateDirect(size)
        pixels = ByteArray(size)
        this.width = width
        this.height = height
    }

    private fun attribute(name: String, offset: Int) {
        val location = GL.glGetAttribLocation(program, name)
        vertices.position(offset)
        GL.glVertexAttribPointer(location, 2, GL.GL_FLOAT, false, 16, vertices)
        GL.glEnableVertexAttribArray(location)
    }

    private fun textureParameters(kind: Int) {
        GL.glTexParameteri(kind, GL.GL_TEXTURE_MIN_FILTER, GL.GL_LINEAR)
        GL.glTexParameteri(kind, GL.GL_TEXTURE_MAG_FILTER, GL.GL_LINEAR)
        GL.glTexParameteri(kind, GL.GL_TEXTURE_WRAP_S, GL.GL_CLAMP_TO_EDGE)
        GL.glTexParameteri(kind, GL.GL_TEXTURE_WRAP_T, GL.GL_CLAMP_TO_EDGE)
    }

    private fun createProgram(): Int {
        val result = GL.glCreateProgram()
        try {
            attachShader(result, GL.GL_VERTEX_SHADER, """
                attribute vec2 position;
                attribute vec2 uv;
                uniform mat4 transform;
                varying mediump vec2 coordinates;
                void main() {
                    gl_Position = vec4(position, 0.0, 1.0);
                    coordinates = (transform * vec4(uv, 0.0, 1.0)).xy;
                }
            """.trimIndent())
            attachShader(result, GL.GL_FRAGMENT_SHADER, """
                #extension GL_OES_EGL_image_external : require
                precision mediump float;
                uniform samplerExternalOES image;
                varying mediump vec2 coordinates;
                void main() {
                    gl_FragColor = texture2D(image, coordinates);
                }
            """.trimIndent())
            GL.glLinkProgram(result)
            val status = IntArray(1)
            GL.glGetProgramiv(result, GL.GL_LINK_STATUS, status, 0)
            check(status[0] != 0) { GL.glGetProgramInfoLog(result) }
            return result
        } catch (error: RuntimeException) {
            GL.glDeleteProgram(result)
            throw error
        }
    }

    private fun attachShader(program: Int, kind: Int, source: String) {
        val shader = GL.glCreateShader(kind)
        try {
            GL.glShaderSource(shader, source)
            GL.glCompileShader(shader)
            val status = IntArray(1)
            GL.glGetShaderiv(shader, GL.GL_COMPILE_STATUS, status, 0)
            check(status[0] != 0) { GL.glGetShaderInfoLog(shader) }
            GL.glAttachShader(program, shader)
        } finally {
            GL.glDeleteShader(shader)
        }
    }

    private fun checkGl() {
        val error = GL.glGetError()
        check(error == GL.GL_NO_ERROR) { "Android video GL error 0x${error.toString(16)}" }
    }

    override fun close() {
        texture?.setOnFrameAvailableListener(null)
        surface?.release()
        texture?.release()
        surface = null
        texture = null
        if (display != EGL.EGL_NO_DISPLAY) {
            EGL.eglMakeCurrent(display, EGL.EGL_NO_SURFACE, EGL.EGL_NO_SURFACE, EGL.EGL_NO_CONTEXT)
            if (context != EGL.EGL_NO_CONTEXT) EGL.eglDestroyContext(display, context)
            if (pbuffer != EGL.EGL_NO_SURFACE) EGL.eglDestroySurface(display, pbuffer)
            EGL.eglTerminate(display)
        }
        EGL.eglReleaseThread()
        readback = null
        pixels = null
    }
}
