# A lock held around statements: a synchronized block, what follows its release after it.
.class public Lt/smali/Sync;
.super Ljava/lang/Object;

.field private final lock:Ljava/lang/Object;
.field private n:I

.method public constructor <init>()V
    .registers 2
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    new-instance v0, Ljava/lang/Object;
    invoke-direct {v0}, Ljava/lang/Object;-><init>()V
    iput-object v0, p0, Lt/smali/Sync;->lock:Ljava/lang/Object;
    return-void
.end method

.method public bump()V
    .registers 4
    iget-object v0, p0, Lt/smali/Sync;->lock:Ljava/lang/Object;
    monitor-enter v0
    :try_start
    iget v1, p0, Lt/smali/Sync;->n:I
    add-int/lit8 v1, v1, 0x1
    iput v1, p0, Lt/smali/Sync;->n:I
    monitor-exit v0
    :try_end
    .catchall {:try_start .. :try_end} :handler
    invoke-virtual {p0}, Ljava/lang/Object;->notify()V
    return-void
    :handler
    move-exception v2
    monitor-exit v0
    throw v2
.end method

.method public take()I
    .registers 4
    monitor-enter p0
    :try_start
    iget v0, p0, Lt/smali/Sync;->n:I
    :try_end
    .catchall {:try_start .. :try_end} :handler
    if-nez v0, :more
    monitor-exit p0
    const/4 v1, -0x1
    return v1
    :more
    :try_start2
    add-int/lit8 v0, v0, -0x1
    iput v0, p0, Lt/smali/Sync;->n:I
    :try_end2
    .catchall {:try_start2 .. :try_end2} :handler
    monitor-exit p0
    return v0
    :handler
    move-exception v2
    monitor-exit p0
    throw v2
.end method
