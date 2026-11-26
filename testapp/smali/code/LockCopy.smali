# A synchronized block whose release handler copies the exception before releasing the
# lock and throwing the copy.
.class public Lt/smali/LockCopy;
.super Ljava/lang/Object;
.field public n:I

.method public constructor <init>()V
    .registers 1
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method

.method public bump(Ljava/lang/Object;)I
    .registers 4
    monitor-enter p1
    :b0
    iget v0, p0, Lt/smali/LockCopy;->n:I
    add-int/lit8 v0, v0, 1
    iput v0, p0, Lt/smali/LockCopy;->n:I
    monitor-exit p1
    :b1
    .catchall {:b0 .. :b1} :rel
    return v0
    :rel
    move-exception v1
    move-object v2, v1
    monitor-exit p1
    throw v2
.end method

# The same, the release retried by its own handler (the copy made again each time).
.method public again(Ljava/lang/Object;)I
    .registers 4
    monitor-enter p1
    :b0
    iget v0, p0, Lt/smali/LockCopy;->n:I
    add-int/lit8 v0, v0, 2
    iput v0, p0, Lt/smali/LockCopy;->n:I
    monitor-exit p1
    :b1
    .catchall {:b0 .. :b1} :rel
    return v0
    :rel
    move-exception v1
    move-object v2, v1
    :r0
    monitor-exit p1
    :r1
    .catchall {:r0 .. :r1} :rel
    throw v2
.end method
