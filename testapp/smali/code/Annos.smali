.class public final Lt/smali/Annos;
.super Ljava/lang/Object;
.implements Ljava/lang/Runnable;

# Annotation values of every encoded_value kind, odd system annotations and malformed signatures.

.annotation runtime Lt/smali/Annos$Values;
    nothing = null
    method = Ljava/lang/Object;->toString()Ljava/lang/String;
    field = Ljava/lang/Integer;->MAX_VALUE:I
    enumValue = .enum Ljava/lang/annotation/ElementType;->TYPE:Ljava/lang/annotation/ElementType;
    nested = .subannotation Lt/smali/Annos$Values;
        empty = {}
    .end subannotation
    empty = {}
    mixed = {
        0x1,
        "two",
        Ljava/lang/String;
    }
    byteValue = 0x7ft
    shortValue = -0x8000s
    charValue = '\u0000'
    floatValue = NaNf
    doubleValue = -Infinity
    longValue = 0x7fffffffffffffffL
    boolValue = false
    methodType = (I)V
    handle = invoke-static@Ljava/lang/Integer;->toString(I)Ljava/lang/String;
.end annotation

# Malformed generic signature: an unterminated type argument list.
.annotation system Ldalvik/annotation/Signature;
    value = {
        "Ljava/lang/Object;Ljava/lang/Runnable<",
        "TT;"
    }
.end annotation

# Throws listing a type that is not Throwable.
.method public run()V
    .registers 1
    .annotation system Ldalvik/annotation/Throws;
        value = {
            Ljava/lang/String;,
            Ljava/io/IOException;
        }
    .end annotation
    return-void
.end method

# Field signature that disagrees with the field type.
.field public mismatch:Ljava/util/List;
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "Ljava/util/Map<",
            "Ljava/lang/String;",
            "Ljava/lang/Integer;",
            ">;"
        }
    .end annotation
.end field

# Method signature with a type variable that is never declared.
.method public undeclared()Ljava/lang/Object;
    .registers 2
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "()TU;"
        }
    .end annotation
    const/4 v0, 0x0
    return-object v0
.end method

# Method signature whose parameter count differs from the descriptor.
.method public constructor <init>(Ljava/lang/Object;I)V
    .registers 3
    .annotation system Ldalvik/annotation/Signature;
        value = {
            "(I)V"
        }
    .end annotation
    invoke-direct {p0}, Ljava/lang/Object;-><init>()V
    return-void
.end method
