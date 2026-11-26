# (see SyncE) A release followed by `notify()`: left.
.class public Lt/smali/SyncN;
.super Ljava/lang/Object;
.field private n:I
.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
.method public take()V
    .registers 3
    monitor-enter p0
    :try_start
    iget v0, p0, Lt/smali/SyncN;->n:I
    :try_end
    .catchall {:try_start .. :try_end} :handler
    if-nez v0, :more
    monitor-exit p0
    invoke-virtual {p0}, Ljava/lang/Object;->notify()V
    return-void
    :more
    :try_start2
    add-int/lit8 v0, v0, -0x1
    iput v0, p0, Lt/smali/SyncN;->n:I
    monitor-exit p0
    :try_end2
    .catchall {:try_start2 .. :try_end2} :handler
    return-void
    :handler
    move-exception v1
    :try_start3
    monitor-exit p0
    :try_end3
    .catchall {:try_start3 .. :try_end3} :handler
    throw v1
.end method
