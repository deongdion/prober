.class public Lt/smali/LockGap;
# A lock taken in a try with a block between it and the region it guards: kept as the
# code has it (the block runs holding the lock).
.super Ljava/lang/Object;
.field public lock:Ljava/lang/Object;
.field public n:I

.method public constructor <init>()V
    .registers 2
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    new-instance v0, Ljava/lang/Object;
    invoke-direct {v0}, Ljava/lang/Object;-><init>()V
    iput-object v0, p0, Lt/smali/LockGap;->lock:Ljava/lang/Object;
    return-void
.end method

.method public static held(Ljava/lang/Object;)Z
    .registers 2
    invoke-static {p0}, Ljava/lang/Thread;->holdsLock(Ljava/lang/Object;)Z
    move-result v0
    return v0
.end method

# alone: try holds only the enter; an if block between it and the region
.method public m1(Z)I
    .registers 5
    iget-object v0, p0, Lt/smali/LockGap;->lock:Ljava/lang/Object;
    :a0
    monitor-enter v0
    :a1
    .catch Ljava/lang/Throwable; {:a0 .. :a1} :h
    if-eqz p1, :skip
    invoke-static {v0}, Lt/smali/LockGap;->held(Ljava/lang/Object;)Z
    move-result v1
    iput v1, p0, Lt/smali/LockGap;->n:I
    :skip
    :b0
    iget v1, p0, Lt/smali/LockGap;->n:I
    add-int/lit8 v1, v1, 10
    iput v1, p0, Lt/smali/LockGap;->n:I
    monitor-exit v0
    :b1
    .catchall {:b0 .. :b1} :rel
    const/4 v1, 1
    return v1
    :rel
    move-exception v1
    :r0
    monitor-exit v0
    :r1
    .catchall {:r0 .. :r1} :rel
    :t0
    throw v1
    :t1
    .catch Ljava/lang/Throwable; {:t0 .. :t1} :h
    :h
    move-exception v1
    const/4 v1, -1
    return v1
.end method

# not alone: the load in it too
.method public m2(Z)I
    .registers 5
    :a0
    iget-object v0, p0, Lt/smali/LockGap;->lock:Ljava/lang/Object;
    monitor-enter v0
    :a1
    .catch Ljava/lang/Throwable; {:a0 .. :a1} :h
    if-eqz p1, :skip
    invoke-static {v0}, Lt/smali/LockGap;->held(Ljava/lang/Object;)Z
    move-result v1
    iput v1, p0, Lt/smali/LockGap;->n:I
    :skip
    :b0
    iget v1, p0, Lt/smali/LockGap;->n:I
    add-int/lit8 v1, v1, 10
    iput v1, p0, Lt/smali/LockGap;->n:I
    monitor-exit v0
    :b1
    .catchall {:b0 .. :b1} :rel
    const/4 v1, 1
    return v1
    :rel
    move-exception v1
    :r0
    monitor-exit v0
    :r1
    .catchall {:r0 .. :r1} :rel
    :t0
    throw v1
    :t1
    .catch Ljava/lang/Throwable; {:t0 .. :t1} :h
    :h
    move-exception v1
    const/4 v1, -1
    return v1
.end method
