//! Lets the engine work in threads of its own, and brings its news to the window.
use engine::Work;
use gpui::Context;
use std::sync::Arc;

enum News<M, T> {
    Step(M),
    End(T),
}

/// Tells the window how far the work is.
pub type Tell<'a, M> = &'a (dyn Fn(M) + Sync);

/// A window that lets the engine work.
pub trait Works: Sized + 'static {
    /// Nothing when it only shows made-up apps.
    fn engine(&self) -> Option<Arc<Work>>;

    /// The work crashed, so it never gives a result.
    fn broke(&mut self, cx: &mut Context<Self>);

    /// Does something that takes time. `heard` gets every step and `done` the result.
    fn work_on<M: Send + 'static, T: Send + 'static>(
        &self,
        cx: &mut Context<Self>,
        job: impl FnOnce(&Work, Tell<M>) -> T + Send + 'static,
        heard: impl Fn(&mut Self, M, &mut Context<Self>) + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        let Some(work) = self.engine() else { return };
        let (send, news) = async_channel::unbounded();
        std::thread::spawn(move || {
            let result = job(&work, &|step| _ = send.send_blocking(News::Step(step)));
            _ = send.send_blocking(News::End(result));
        });
        cx.spawn(async move |this, cx| {
            let mut done = Some(done);
            while let Ok(one) = news.recv().await {
                let is_open = this.update(cx, |this, cx| match one {
                    News::Step(step) => heard(this, step, cx),
                    News::End(result) => {
                        if let Some(done) = done.take() {
                            done(this, result, cx);
                        }
                    }
                });
                // The window is closed.
                if is_open.is_err() {
                    return;
                }
            }
            if done.is_some() {
                _ = this.update(cx, |this, cx| this.broke(cx));
            }
        })
        .detach();
    }

    fn work<T: Send + 'static>(&self, cx: &mut Context<Self>, job: impl FnOnce(&Work) -> T + Send + 'static, done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static) {
        self.work_on(cx, move |work, _: Tell<()>| job(work), |_, (), _| {}, done);
    }
}
