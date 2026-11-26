# A synchronized method taking the lock on this for the whole call in its code: the
# instructions left out (Java takes it for the method). Kept where they do more: a call
# after the release (run without the lock) or before the lock is taken, a return
# without the release, a call that may throw with the lock held and no handler for any
# exception, this overwritten, the method not synchronized. A handler releasing it and
# throwing into another range (h: one returning) stays; one reaching the release by goto
# (i) goes. Kept: a loop after the release (spin), a release through a copy of this (j)
# or a copy of a copy (k). A static one's lock on its class literal: left out (sa; sb
# loading it again to release); kept on another class (sc) or a register written
# otherwise too (sd) or a parameter's (pa, locking the argument first).
.class public Lt/smali/OwnLock;
.super Ljava/lang/Object;
.field public n:I
.method public declared-synchronized a()V
    .registers 3
    monitor-enter p0
    :try_start
    iget v0, p0, Lt/smali/OwnLock;->n:I
    add-int/lit8 v0, v0, 0x1
    iput v0, p0, Lt/smali/OwnLock;->n:I
    invoke-static {}, Lt/smali/OwnLock;->tick()V
    monitor-exit p0
    :try_end
    .catchall {:try_start .. :try_end} :handler
    return-void
    :handler
    move-exception v1
    :try_start2
    monitor-exit p0
    :try_end2
    .catchall {:try_start2 .. :try_end2} :handler
    throw v1
.end method
.method public declared-synchronized b()V
    .registers 3
    monitor-enter p0
    :try_start
    iget v0, p0, Lt/smali/OwnLock;->n:I
    add-int/lit8 v0, v0, 0x1
    iput v0, p0, Lt/smali/OwnLock;->n:I
    invoke-static {}, Lt/smali/OwnLock;->tick()V
    monitor-exit p0
    :try_end
    .catchall {:try_start .. :try_end} :handler
    invoke-static {}, Lt/smali/OwnLock;->tick()V
    return-void
    :handler
    move-exception v1
    :try_start2
    monitor-exit p0
    :try_end2
    .catchall {:try_start2 .. :try_end2} :handler
    throw v1
.end method
.method public declared-synchronized c()V
    .registers 3
    invoke-static {}, Lt/smali/OwnLock;->tick()V
    monitor-enter p0
    :try_start
    iget v0, p0, Lt/smali/OwnLock;->n:I
    add-int/lit8 v0, v0, 0x1
    iput v0, p0, Lt/smali/OwnLock;->n:I
    invoke-static {}, Lt/smali/OwnLock;->tick()V
    monitor-exit p0
    :try_end
    .catchall {:try_start .. :try_end} :handler
    return-void
    :handler
    move-exception v1
    :try_start2
    monitor-exit p0
    :try_end2
    .catchall {:try_start2 .. :try_end2} :handler
    throw v1
.end method
.method public declared-synchronized d()V
    .registers 3
    monitor-enter p0
    :try_start
    iget v0, p0, Lt/smali/OwnLock;->n:I
    if-eqz v0, :early
    add-int/lit8 v0, v0, 0x1
    iput v0, p0, Lt/smali/OwnLock;->n:I
    invoke-static {}, Lt/smali/OwnLock;->tick()V
    monitor-exit p0
    :try_end
    .catchall {:try_start .. :try_end} :handler
    return-void
    :early
    return-void
    :handler
    move-exception v1
    :try_start2
    monitor-exit p0
    :try_end2
    .catchall {:try_start2 .. :try_end2} :handler
    throw v1
.end method
.method public declared-synchronized e()V
    .registers 3
    monitor-enter p0
    invoke-static {}, Lt/smali/OwnLock;->tick()V
    :try_start
    iget v0, p0, Lt/smali/OwnLock;->n:I
    add-int/lit8 v0, v0, 0x1
    iput v0, p0, Lt/smali/OwnLock;->n:I
    invoke-static {}, Lt/smali/OwnLock;->tick()V
    monitor-exit p0
    :try_end
    .catchall {:try_start .. :try_end} :handler
    return-void
    :handler
    move-exception v1
    :try_start2
    monitor-exit p0
    :try_end2
    .catchall {:try_start2 .. :try_end2} :handler
    throw v1
.end method
.method public declared-synchronized f()V
    .registers 3
    monitor-enter p0
    :try_start
    iget v0, p0, Lt/smali/OwnLock;->n:I
    add-int/lit8 v0, v0, 0x1
    iput v0, p0, Lt/smali/OwnLock;->n:I
    invoke-static {}, Lt/smali/OwnLock;->tick()V
    monitor-exit p0
    :try_end
    .catchall {:try_start .. :try_end} :handler
    const/4 p0, 0x0
    return-void
    :handler
    move-exception v1
    :try_start2
    monitor-exit p0
    :try_end2
    .catchall {:try_start2 .. :try_end2} :handler
    throw v1
.end method
.method public g()V
    .registers 3
    monitor-enter p0
    :try_start
    iget v0, p0, Lt/smali/OwnLock;->n:I
    add-int/lit8 v0, v0, 0x1
    iput v0, p0, Lt/smali/OwnLock;->n:I
    invoke-static {}, Lt/smali/OwnLock;->tick()V
    monitor-exit p0
    :try_end
    .catchall {:try_start .. :try_end} :handler
    return-void
    :handler
    move-exception v1
    :try_start2
    monitor-exit p0
    :try_end2
    .catchall {:try_start2 .. :try_end2} :handler
    throw v1
.end method
.method public declared-synchronized h()V
    .registers 3
    monitor-enter p0
    :try_start
    invoke-static {}, Lt/smali/OwnLock;->tick()V
    monitor-exit p0
    :try_end
    .catchall {:try_start .. :try_end} :handler
    return-void
    :handler
    move-exception v1
    monitor-exit p0
    :try_start3
    throw v1
    :try_end3
    .catchall {:try_start3 .. :try_end3} :swallow
    :swallow
    return-void
.end method
.method public declared-synchronized i()V
    .registers 3
    monitor-enter p0
    :try_start
    invoke-static {}, Lt/smali/OwnLock;->tick()V
    monitor-exit p0
    :try_end
    .catchall {:try_start .. :try_end} :handler
    return-void
    :tail
    monitor-exit p0
    throw v1
    :handler
    move-exception v1
    goto :tail
.end method
.method public declared-synchronized spin()V
    .registers 3
    monitor-enter p0
    :try_start
    invoke-static {}, Lt/smali/OwnLock;->tick()V
    monitor-exit p0
    :try_end
    .catchall {:try_start .. :try_end} :handler
    :loop
    goto :loop
    :handler
    move-exception v1
    monitor-exit p0
    throw v1
.end method
.method public declared-synchronized j()V
    .registers 3
    monitor-enter p0
    :try_start
    invoke-static {}, Lt/smali/OwnLock;->tick()V
    move-object v0, p0
    monitor-exit v0
    invoke-static {}, Lt/smali/OwnLock;->tick()V
    monitor-enter v0
    monitor-exit p0
    :try_end
    .catchall {:try_start .. :try_end} :handler
    return-void
    :handler
    move-exception v1
    monitor-exit p0
    throw v1
.end method
.method public declared-synchronized k()V
    .registers 4
    monitor-enter p0
    :try_start
    invoke-static {}, Lt/smali/OwnLock;->tick()V
    move-object v0, p0
    move-object v2, v0
    monitor-exit v2
    invoke-static {}, Lt/smali/OwnLock;->tick()V
    monitor-enter v2
    monitor-exit p0
    :try_end
    .catchall {:try_start .. :try_end} :handler
    return-void
    :handler
    move-exception v1
    monitor-exit p0
    throw v1
.end method
.method public static declared-synchronized sa()V
    .registers 2
    const-class v0, Lt/smali/OwnLock;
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
.method public static declared-synchronized sb()V
    .registers 2
    const-class v0, Lt/smali/OwnLock;
    monitor-enter v0
    :try_start
    invoke-static {}, Lt/smali/OwnLock;->tick()V
    monitor-exit v0
    :try_end
    .catchall {:try_start .. :try_end} :handler
    return-void
    :handler
    move-exception v1
    const-class v0, Lt/smali/OwnLock;
    monitor-exit v0
    throw v1
.end method
.method public static declared-synchronized sc()V
    .registers 2
    const-class v0, Ljava/lang/String;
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
.method public static declared-synchronized sd()V
    .registers 2
    const/4 v0, 0x0
    const-class v0, Lt/smali/OwnLock;
    const-class v0, Lt/smali/OwnLock;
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
.method public static declared-synchronized pa(Ljava/lang/Object;)V
    .registers 2
    monitor-enter p0
    :try_start
    invoke-static {}, Lt/smali/OwnLock;->tick()V
    const-class p0, Lt/smali/OwnLock;
    monitor-exit p0
    :try_end
    .catchall {:try_start .. :try_end} :handler
    return-void
    :handler
    move-exception v0
    monitor-exit p0
    throw v0
.end method
# Taken and released with nothing between (one block): left out too (ee, me).
.method public declared-synchronized ee()V
    .registers 1
    monitor-enter p0
    monitor-exit p0
    return-void
.end method
.method public declared-synchronized me()Ljava/lang/Object;
    .registers 1
    monitor-enter p0
    monitor-exit p0
    return-object p0
.end method
.method public static tick()V
    .registers 0
    return-void
.end method
