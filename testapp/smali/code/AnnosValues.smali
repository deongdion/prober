.class public abstract interface annotation Lt/smali/Annos$Values;
.super Ljava/lang/Object;
.implements Ljava/lang/annotation/Annotation;

# Inner annotation type whose InnerClass flags say static, as R8 may strip them (jadx #2903).
.annotation system Ldalvik/annotation/EnclosingClass;
    value = Lt/smali/Annos;
.end annotation

.annotation system Ldalvik/annotation/InnerClass;
    accessFlags = 0x2609
    name = "Values"
.end annotation

.annotation system Ldalvik/annotation/AnnotationDefault;
    value = .subannotation Lt/smali/Annos$Values;
        longValue = 0x1L
    .end subannotation
.end annotation

.method public abstract longValue()J
.end method
