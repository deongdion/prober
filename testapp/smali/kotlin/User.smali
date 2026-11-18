# An obfuscated Kotlin data class: kotlin.Metadata keeps the class name (d2[0]) and the
# generated toString() keeps the property names.
.class public final La/b;
.super Ljava/lang/Object;
.source "SourceFile"

.annotation runtime Lkotlin/Metadata;
    d1 = {}
    d2 = {
        "Lx/User;",
        "",
        "name",
        "",
        "age",
        ""
    }
    k = 0x1
    mv = {
        0x1,
        0x9,
        0x0
    }
.end annotation

.field private final a:Ljava/lang/String;
.field private final b:I
.field private final c:I

.method public constructor <init>(Ljava/lang/String;II)V
    .registers 4
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    iput-object p1, p0, La/b;->a:Ljava/lang/String;
    iput p2, p0, La/b;->b:I
    iput p3, p0, La/b;->c:I
    return-void
.end method

.method public final c()I
    .registers 2
    iget v0, p0, La/b;->c:I
    return v0
.end method

.method public toString()Ljava/lang/String;
    .registers 3
    new-instance v0, Ljava/lang/StringBuilder;
    invoke-direct {v0}, Ljava/lang/StringBuilder;-><init>()V
    const-string v1, "User(name="
    invoke-virtual {v0, v1}, Ljava/lang/StringBuilder;->append(Ljava/lang/String;)Ljava/lang/StringBuilder;
    iget-object v1, p0, La/b;->a:Ljava/lang/String;
    invoke-virtual {v0, v1}, Ljava/lang/StringBuilder;->append(Ljava/lang/String;)Ljava/lang/StringBuilder;
    const-string v1, ", age="
    invoke-virtual {v0, v1}, Ljava/lang/StringBuilder;->append(Ljava/lang/String;)Ljava/lang/StringBuilder;
    iget v1, p0, La/b;->b:I
    invoke-virtual {v0, v1}, Ljava/lang/StringBuilder;->append(I)Ljava/lang/StringBuilder;
    const-string v1, ")"
    invoke-virtual {v0, v1}, Ljava/lang/StringBuilder;->append(Ljava/lang/String;)Ljava/lang/StringBuilder;
    invoke-virtual {v0}, Ljava/lang/StringBuilder;->toString()Ljava/lang/String;
    move-result-object v0
    return-object v0
.end method
