import Foundation
import Libmpv
import OpenGLES
import QuartzCore
import SwiftUI
import UIKit

/// The view mpv draws into, through its render API with OpenGL ES (deprecated on tvOS, still what
/// libmpv's render API offers there), as the iPhone app's `ios/mpv_view.m` does.
///
/// A display link on the main thread asks for a frame each screen refresh; drawing runs on a
/// serial queue of its own with the GL context current there. tvOS ends apps that use OpenGL ES in
/// the background, so drawing stops before the app goes there and starts again when it comes back.
final class MpvVideoView: UIView {
    override class var layerClass: AnyClass { CAEAGLLayer.self }

    private let renderer: MpvRenderer
    private var link: CADisplayLink?
    private var invalidated = false

    init(handle: OpaquePointer) throws {
        renderer = try MpvRenderer(handle: handle)
        super.init(frame: .zero)
        isUserInteractionEnabled = false
        isOpaque = true
        backgroundColor = .black
        contentScaleFactor = UIScreen.main.nativeScale
        let layer = self.layer as! CAEAGLLayer
        layer.isOpaque = true
        layer.drawableProperties = [
            kEAGLDrawablePropertyRetainedBacking: false,
            kEAGLDrawablePropertyColorFormat: kEAGLColorFormatRGBA8,
        ]
        let initiallyActive = UIApplication.shared.applicationState != .background
        renderer.setActive(initiallyActive)

        let tick = Tick(view: self)
        let link = CADisplayLink(target: tick, selector: #selector(Tick.tick(_:)))
        link.isPaused = !initiallyActive
        link.add(to: .main, forMode: .common)
        self.link = link
        let centre = NotificationCenter.default
        centre.addObserver(self, selector: #selector(didEnterBackground), name: UIApplication.didEnterBackgroundNotification, object: nil)
        centre.addObserver(self, selector: #selector(willEnterForeground), name: UIApplication.willEnterForegroundNotification, object: nil)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("not from a storyboard") }

    deinit {
        renderer.free(allowGL: nil)
    }

    /// Safe off-main-actor handle used by `MpvPlayer.deinit` if `invalidate()` was never called.
    nonisolated var rendererTeardown: @Sendable () -> Void {
        let renderer = self.renderer
        return { renderer.free(allowGL: nil) }
    }

    override func didMoveToWindow() {
        super.didMoveToWindow()
        guard let window else { return }
        let scale = window.screen.nativeScale
        if scale > 0 && abs(contentScaleFactor - scale) > 0.01 {
            contentScaleFactor = scale
        }
        if bounds.width > 0 && bounds.height > 0 {
            renderer.resized()
        }
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        if bounds.width > 0 && bounds.height > 0 {
            renderer.resized()
        }
    }

    private func setActive(_ active: Bool) {
        guard !invalidated else { return }
        link?.isPaused = !active
        renderer.setActive(active)
    }

    @objc private func didEnterBackground() { setActive(false) }

    @objc private func willEnterForeground() { setActive(true) }

    /// Each screen refresh, on the main thread.
    fileprivate func tick() {
        guard !invalidated,
              window != nil,
              bounds.width > 0,
              bounds.height > 0,
              UIApplication.shared.applicationState != .background
        else { return }
        renderer.drawIfNeeded(on: layer as! CAEAGLLayer)
    }

    /// Stops drawing and frees the render context. On the main thread, before the core goes.
    func invalidate() {
        guard !invalidated else { return }
        invalidated = true
        link?.invalidate()
        link = nil
        NotificationCenter.default.removeObserver(self)
        renderer.free(allowGL: UIApplication.shared.applicationState != .background)
    }
}

/// mpv's render context and the GL state it draws with, used on a serial queue of its own.
private final class MpvRenderer: @unchecked Sendable {
    enum Failure: LocalizedError {
        case context
        case render(String)

        var errorDescription: String? {
            switch self {
            case .context: return "no OpenGL ES context"
            case let .render(reason): return reason
            }
        }
    }

    private let context: EAGLContext
    private let queue = DispatchQueue(label: "polarity.mpv-draw")
    private let flags = DrawFlags()
    private var flagsRef: Unmanaged<DrawFlags>?
    private var render: OpaquePointer? // `queue` only, after init
    private var framebuffer: GLuint = 0, colour: GLuint = 0
    private var width: GLint = 0, height: GLint = 0

    init(handle: OpaquePointer) throws {
        guard let context = EAGLContext(api: .openGLES3) else { throw Failure.context }
        self.context = context
        let previous = EAGLContext.current()
        guard EAGLContext.setCurrent(context) else { throw Failure.context }
        var made: OpaquePointer?
        let r: Int32 = "opengl".withCString { api in
            var gl = mpv_opengl_init_params(get_proc_address: glProcAddress, get_proc_address_ctx: nil)
            return withUnsafeMutablePointer(to: &gl) { glPointer in
                var params = [
                    mpv_render_param(type: MPV_RENDER_PARAM_API_TYPE, data: UnsafeMutableRawPointer(mutating: api)),
                    mpv_render_param(type: MPV_RENDER_PARAM_OPENGL_INIT_PARAMS, data: UnsafeMutableRawPointer(glPointer)),
                    mpv_render_param(type: MPV_RENDER_PARAM_INVALID, data: nil),
                ]
                return mpv_render_context_create(&made, handle, &params)
            }
        }
        EAGLContext.setCurrent(previous)
        guard r >= 0, let made else { throw Failure.render(String(cString: mpv_error_string(r))) }
        render = made
        let retained = Unmanaged.passRetained(flags)
        flagsRef = retained
        mpv_render_context_set_update_callback(made, { ctx in
            guard let ctx else { return }
            Unmanaged<DrawFlags>.fromOpaque(ctx).takeUnretainedValue().markFrame()
        }, retained.toOpaque())
        flags.markResized()
    }

    func resized() {
        flags.markResized()
    }

    /// Off: no GL call may follow, so this waits for a draw in flight. On: the last frame again.
    func setActive(_ active: Bool) {
        if active {
            flags.activate()
            return
        }
        guard flags.deactivate() else { return }
        queue.sync {
            guard self.render != nil, EAGLContext.setCurrent(self.context) else { return }
            glFinish()
            EAGLContext.setCurrent(nil)
        }
    }

    /// Allocates/resizes `CAEAGLLayer` renderbuffer storage synchronously on the main thread while
    /// `flags.drawing` holds `queue` idle, then dispatches drawing to `queue`.
    @MainActor
    func drawIfNeeded(on layer: CAEAGLLayer) {
        guard let needsResize = flags.beginDraw() else { return }
        if needsResize {
            makeBuffersOnMain(on: layer)
        }
        guard width > 0, height > 0 else {
            flags.finishDrawing()
            return
        }
        let fbo = framebuffer
        let colourBuffer = colour
        let w = width
        let h = height
        queue.async {
            self.draw(fbo: fbo, colour: colourBuffer, width: w, height: h)
            self.flags.finishDrawing()
        }
    }

    /// (Re)makes the framebuffer at the layer's current size strictly on the main thread.
    @MainActor
    private func makeBuffersOnMain(on layer: CAEAGLLayer) {
        guard EAGLContext.setCurrent(context) else {
            width = 0
            height = 0
            return
        }
        defer { EAGLContext.setCurrent(nil) }
        if framebuffer == 0 {
            glGenFramebuffers(1, &framebuffer)
            glGenRenderbuffers(1, &colour)
        }
        glBindFramebuffer(GLenum(GL_FRAMEBUFFER), framebuffer)
        glBindRenderbuffer(GLenum(GL_RENDERBUFFER), colour)
        guard context.renderbufferStorage(Int(GL_RENDERBUFFER), from: layer) else {
            width = 0
            height = 0
            return
        }
        glFramebufferRenderbuffer(GLenum(GL_FRAMEBUFFER), GLenum(GL_COLOR_ATTACHMENT0), GLenum(GL_RENDERBUFFER), colour)
        glGetRenderbufferParameteriv(GLenum(GL_RENDERBUFFER), GLenum(GL_RENDERBUFFER_WIDTH), &width)
        glGetRenderbufferParameteriv(GLenum(GL_RENDERBUFFER), GLenum(GL_RENDERBUFFER_HEIGHT), &height)
        if glCheckFramebufferStatus(GLenum(GL_FRAMEBUFFER)) != GLenum(GL_FRAMEBUFFER_COMPLETE) {
            width = 0
            height = 0
        }
        glFlush()
    }

    private func draw(fbo: GLuint, colour: GLuint, width: GLint, height: GLint) {
        guard flags.isDrawable, let render else { return }
        guard EAGLContext.setCurrent(context) else { return }
        defer { EAGLContext.setCurrent(nil) }
        mpv_render_context_update(render)
        glBindFramebuffer(GLenum(GL_FRAMEBUFFER), fbo)
        var target = mpv_opengl_fbo(fbo: Int32(fbo), w: width, h: height, internal_format: 0)
        var flip: Int32 = 1
        let r: Int32 = withUnsafeMutablePointer(to: &target) { targetPointer in
            withUnsafeMutablePointer(to: &flip) { flipPointer in
                var params = [
                    mpv_render_param(type: MPV_RENDER_PARAM_OPENGL_FBO, data: UnsafeMutableRawPointer(targetPointer)),
                    mpv_render_param(type: MPV_RENDER_PARAM_FLIP_Y, data: UnsafeMutableRawPointer(flipPointer)),
                    mpv_render_param(type: MPV_RENDER_PARAM_INVALID, data: nil),
                ]
                return mpv_render_context_render(render, &params)
            }
        }
        // A frame mpv couldn't draw shows black, never what the buffer held before.
        if r < 0 {
            glClearColor(0, 0, 0, 1)
            glClear(GLbitfield(GL_COLOR_BUFFER_BIT))
        }
        glBindRenderbuffer(GLenum(GL_RENDERBUFFER), colour)
        context.presentRenderbuffer(Int(GL_RENDERBUFFER))
        mpv_render_context_report_swap(render)
    }

    /// Frees the render context with its GL context current in the foreground, skipping GL commands
    /// while backgrounded so tvOS never terminates the app for background GPU usage.
    func free(allowGL: Bool?) {
        let (alreadyInvalidated, wasActive) = flags.invalidate()
        guard !alreadyInvalidated else { return }
        let canUseGL = allowGL ?? wasActive
        queue.sync {
            let hasContext = canUseGL && EAGLContext.setCurrent(self.context)
            if !hasContext {
                EAGLContext.setCurrent(nil)
            }
            if let render = self.render {
                mpv_render_context_set_update_callback(render, nil, nil)
                mpv_render_context_free(render)
                self.render = nil
            }
            if hasContext, self.framebuffer != 0 {
                glDeleteFramebuffers(1, &self.framebuffer)
                glDeleteRenderbuffers(1, &self.colour)
            }
            self.framebuffer = 0
            self.colour = 0
            self.width = 0
            self.height = 0
            if hasContext {
                glFinish()
                EAGLContext.setCurrent(nil)
            }
        }
        flagsRef?.release()
        flagsRef = nil
    }
}

/// What the main thread, the draw queue and mpv's update callback tell each other.
private final class DrawFlags: @unchecked Sendable {
    private let lock = NSLock()
    private var _frame = false, _redraw = false, _resize = false, _drawing = false, _active = false, _invalidated = false

    private func locked<T>(_ body: () -> T) -> T {
        lock.lock()
        defer { lock.unlock() }
        return body()
    }

    var isDrawable: Bool {
        locked { _active && !_invalidated }
    }

    func markFrame() {
        locked { _frame = true }
    }

    func markResized() {
        locked {
            _resize = true
            _redraw = true
        }
    }

    func activate() {
        locked {
            guard !_invalidated else { return }
            _active = true
            _redraw = true
        }
    }

    /// Transitions active -> inactive; returns `true` only if previously active.
    func deactivate() -> Bool {
        locked {
            guard _active else { return false }
            _active = false
            return true
        }
    }

    /// Atomically checks whether a draw should start, claims `_drawing`, and consumes pending flags
    /// so concurrent `layoutSubviews()` or mpv callbacks during rendering are never dropped.
    /// Returns `nil` when no draw is needed, or `Bool` indicating whether buffers must be resized.
    func beginDraw() -> Bool? {
        locked {
            guard _active, !_invalidated, !_drawing, (_frame || _redraw || _resize) else { return nil }
            let needsResize = _resize
            _drawing = true
            _frame = false
            _redraw = false
            _resize = false
            return needsResize
        }
    }

    func finishDrawing() {
        locked { _drawing = false }
    }

    func invalidate() -> (alreadyInvalidated: Bool, wasActive: Bool) {
        locked {
            let already = _invalidated
            let was = _active
            _invalidated = true
            _active = false
            return (already, was)
        }
    }
}

/// The display link's target: it holds the view weakly, so the link (which retains its target)
/// doesn't keep the view alive. The link calls it on the main thread.
@MainActor
private final class Tick: NSObject {
    weak var view: MpvVideoView?

    init(view: MpvVideoView) { self.view = view }

    @objc func tick(_ link: CADisplayLink) {
        guard let view else {
            link.invalidate()
            return
        }
        view.tick()
    }
}

/// OpenGL ES's functions for mpv, by name.
private func glProcAddress(_ ctx: UnsafeMutableRawPointer?, _ name: UnsafePointer<CChar>?) -> UnsafeMutableRawPointer? {
    guard let name, let gl = openGLES else { return nil }
    return dlsym(gl, name)
}

private nonisolated(unsafe) let openGLES: UnsafeMutableRawPointer? = dlopen("/System/Library/Frameworks/OpenGLES.framework/OpenGLES", RTLD_LAZY | RTLD_LOCAL)

/// The player's video for SwiftUI.
struct MpvVideo: UIViewRepresentable {
    let view: MpvVideoView

    func makeUIView(context: Context) -> MpvVideoView { view }

    func updateUIView(_ uiView: MpvVideoView, context: Context) {}
}
