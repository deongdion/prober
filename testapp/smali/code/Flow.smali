.class public Lt/smali/Flow;
.super Ljava/lang/Object;
.source ""

# A loop entered at two places (irreducible): no blocks and loops, so labels and goto.

.method public static twoHeads(I)I
    .registers 1
    if-eqz p0, :b
    :a
    add-int/lit8 p0, p0, 0x1
    :b
    add-int/lit8 p0, p0, 0x2
    if-nez p0, :a
    return p0
.end method

# Two cases to one target, written once.
.method public static shared(I)I
    .registers 1
    packed-switch p0, :tbl
    const/4 p0, 0x0
    return p0
    :one
    const/4 p0, 0x1
    return p0
    :tbl
    .packed-switch 0x1
        :one
        :one
    .end packed-switch
.end method

# An `if` going where it falls through: no test written.
.method public static same(I)I
    .registers 2
    if-eqz p0, :next
    :next
    return p0
.end method

# Two ranges with one handler around a call that may throw outside them: one `try`
# each, the call between them in none.
.method public static gap(Ljava/lang/Object;)I
    .registers 2
    :a
    invoke-virtual {p0}, Ljava/lang/Object;->hashCode()I
    :b
    invoke-virtual {p0}, Ljava/lang/Object;->toString()Ljava/lang/String;
    :c
    invoke-virtual {p0}, Ljava/lang/Object;->hashCode()I
    move-result v0
    :d
    return v0
    .catchall {:a .. :b} :h
    .catchall {:c .. :d} :h
    :h
    move-exception v0
    const/4 v0, 0
    return v0
.end method

# A catch of Throwable and a catch-all after it: the second is never taken, one `catch`.
.method public static twice(Ljava/lang/Object;)I
    .registers 2
    :a
    invoke-virtual {p0}, Ljava/lang/Object;->hashCode()I
    move-result v0
    :b
    return v0
    .catch Ljava/lang/Throwable; {:a .. :b} :h
    .catchall {:a .. :b} :g
    :h
    const/4 v0, 3
    return v0
    :g
    const/4 v0, 4
    return v0
.end method

# A line between two statements of one range: one `try`, the line in it.
.method public static lines(Ljava/lang/Object;)V
    .registers 1
    :a
    .line 7
    invoke-virtual {p0}, Ljava/lang/Object;->hashCode()I
    .line 8
    invoke-virtual {p0}, Ljava/lang/Object;->toString()Ljava/lang/String;
    :b
    return-void
    .catchall {:a .. :b} :h
    :h
    return-void
.end method

# A `new` and its constructor call in one range: one statement, in a `try`.
.method public static make()Ljava/lang/Object;
    .registers 1
    :a
    new-instance v0, Ljava/lang/Object;
    invoke-direct {v0}, Ljava/lang/Object;-><init>()V
    :b
    return-object v0
    .catchall {:a .. :b} :h
    :h
    const/4 v0, 0
    return-object v0
.end method

# A release throwing back into its handler, which is entered from two places: blocks,
# with that throw noted rather than caught.
.method public static release(Ljava/lang/Object;Z)V
    .registers 2
    if-eqz p1, :x
    :h
    const/4 p1, 0
    :x
    monitor-exit p0
    :end
    return-void
    .catchall {:x .. :end} :h
.end method

# A loop never left: no block around it, no last `continue`, no label.
.method public static spin(I)V
    .registers 1
    :top
    add-int/lit8 p0, p0, 1
    goto :top
.end method
