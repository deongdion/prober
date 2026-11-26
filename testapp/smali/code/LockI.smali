# An interface's static synchronized method: Java has no synchronized one there, so the
# lock its code takes on the interface stays and the modifier is left out.
.class public interface abstract Lt/smali/LockI;
.super Ljava/lang/Object;
.method public static declared-synchronized m()V
    .registers 2
    const-class v0, Lt/smali/LockI;
    monitor-enter v0
    :try_start
    invoke-static {}, Lt/smali/OwnLock;->tick()V
    monitor-exit v0
    :try_end
    .catchall {:try_start .. :try_end} :handler
    return-void
    :handler
    move-exception v1
    monitor-exit v0
    throw v1
.end method
