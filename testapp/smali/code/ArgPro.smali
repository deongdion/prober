# Statements before a superclass constructor call computing one of its arguments (a
# check, then a message built): run by a static method called in the argument's place.
# Another whose value is read after the call too stays. One reading through a method
# declaring a checked exception: the statement, moved, wrapped where it goes.
.class public Lt/smali/ArgPro;
.super Lt/smali/ArgBase;
.field public t:Ljava/lang/String;
.method public constructor <init>(Ljava/lang/String;I)V
    .registers 5
    const-string v0, "kind"
    invoke-static {p1, v0}, Ljava/util/Objects;->requireNonNull(Ljava/lang/Object;Ljava/lang/String;)Ljava/lang/Object;
    new-instance v0, Ljava/lang/StringBuilder;
    const-string v1, "Failed: "
    invoke-direct {v0, v1}, Ljava/lang/StringBuilder;-><init>(Ljava/lang/String;)V
    invoke-virtual {v0, p1}, Ljava/lang/StringBuilder;->append(Ljava/lang/String;)Ljava/lang/StringBuilder;
    invoke-virtual {v0}, Ljava/lang/StringBuilder;->toString()Ljava/lang/String;
    move-result-object v0
    invoke-direct {p0, v0, p2}, Lt/smali/ArgBase;-><init>(Ljava/lang/String;I)V
    return-void
.end method
.method public constructor <init>(Ljava/lang/String;)V
    .registers 4
    invoke-static {p1}, Ljava/lang/String;->valueOf(Ljava/lang/Object;)Ljava/lang/String;
    move-result-object v0
    const/4 v1, 0x0
    invoke-direct {p0, v0, v1}, Lt/smali/ArgBase;-><init>(Ljava/lang/String;I)V
    iput-object v0, p0, Lt/smali/ArgPro;->t:Ljava/lang/String;
    return-void
.end method
# The argument read through a method declaring a checked exception: the statement
# moved is wrapped in the method it moves to.
.method public constructor <init>(Ljava/io/InputStream;)V
    .registers 4
    invoke-static {p1}, Lt/smali/Thrower;->b(Ljava/io/InputStream;)I
    move-result v0
    const-string v1, "n"
    invoke-static {v0}, Ljava/lang/String;->valueOf(I)Ljava/lang/String;
    move-result-object v1
    const/4 v0, 0x0
    invoke-direct {p0, v1, v0}, Lt/smali/ArgBase;-><init>(Ljava/lang/String;I)V
    return-void
.end method
